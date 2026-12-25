//! Plain lane ids and times, no content: comping knows nothing about what
//! sits on a lane, and these tests prove it.
extern crate std;
use std::{string::ToString, vec, vec::Vec};

use super::{CompingAction::*, *};

fn l(n: u64) -> LaneId {
    LaneId(n)
}

fn c(n: u64) -> CompId {
    CompId(n)
}

/// Three take lanes (1, 2, 3) and comp 10, chosen, taking lane 1 from 0
/// to 4 and lane 2 from 4 to 8 with a 0.1 crossfade either side.
fn comping() -> Comping {
    Comping::from_parts(
        [Lane::new(l(1), "Take 1"), Lane::new(l(2), "Take 2"), Lane::new(l(3), "Take 3")],
        Some(l(3)),
        [Comp {
            areas: vec![
                Area {
                    fade_out: 0.1,
                    ..Area::new(0.0, 4.0, l(1))
                },
                Area {
                    fade_in: 0.1,
                    ..Area::new(4.0, 8.0, l(2))
                },
            ],
            ..Comp::new(c(10), "C1")
        }],
        Some(Choice::Comp(c(10))),
    )
}

fn apply(action: CompingAction) -> Result<Comping, CompingError> {
    comping().apply(&action)
}

fn lane_ids(comping: &Comping) -> Vec<u64> {
    comping.lanes().iter().map(|lane| lane.id.0).collect()
}

/// Each area as (start, end, lane).
fn spans(comping: &Comping, comp: u64) -> Vec<(f64, f64, u64)> {
    comping
        .comp(c(comp))
        .expect("the comp")
        .areas
        .iter()
        .map(|area| (area.start, area.end, area.lane.0))
        .collect()
}

// ── the resolve ─────────────────────────────────────────────────────────

#[test]
fn a_comp_s_segments_are_its_areas_in_order() {
    let segments = comping().segments();
    let lanes: Vec<(f64, f64, u64)> = segments
        .iter()
        .map(|segment| (segment.start, segment.end, segment.lane.0))
        .collect();
    assert_eq!(lanes, [(0.0, 4.0, 1), (4.0, 8.0, 2)]);
    assert_eq!((segments[0].fade_out, segments[1].fade_in), (0.1, 0.1));
}

#[test]
fn a_lane_chosen_throughout_is_one_unbounded_segment_and_no_choice_is_nothing() {
    let take = apply(PlayLane { lane: l(2) }).unwrap();
    let segments = take.segments();
    assert_eq!(segments.len(), 1);
    assert_eq!(
        (segments[0].start, segments[0].end, segments[0].lane),
        (f64::NEG_INFINITY, f64::INFINITY, l(2))
    );
    assert!(apply(SetActiveComp { id: None }).unwrap().segments().is_empty());
}

// ── lanes ───────────────────────────────────────────────────────────────

#[test]
fn add_lane_at_a_place_or_the_bottom() {
    assert_eq!(
        lane_ids(
            &apply(AddLane {
                lane: Lane::new(l(4), "4"),
                at: None
            })
            .unwrap()
        ),
        [1, 2, 3, 4]
    );
    assert_eq!(
        lane_ids(
            &apply(AddLane {
                lane: Lane::new(l(4), "4"),
                at: Some(0)
            })
            .unwrap()
        ),
        [4, 1, 2, 3]
    );
}

#[test]
fn add_lane_is_refused_for_a_taken_id_or_off_the_end() {
    assert_eq!(
        apply(AddLane {
            lane: Lane::new(l(2), "x"),
            at: None
        }),
        Err(CompingError::LaneExists { id: l(2) })
    );
    assert_eq!(
        apply(AddLane {
            lane: Lane::new(l(4), "x"),
            at: Some(4)
        }),
        Err(CompingError::OutOfRange { to: 4, count: 3 })
    );
}

/// The choice made: removing a lane a comp uses repairs the comp (what it
/// took from the lane goes), and clears a record lane or a choice of it.
#[test]
fn removing_a_lane_repairs_what_used_it() {
    let removed = apply(RemoveLane { id: l(1) }).unwrap();
    assert_eq!(lane_ids(&removed), [2, 3]);
    assert_eq!(spans(&removed, 10), [(4.0, 8.0, 2)]);
    let no_record = apply(RemoveLane { id: l(3) }).unwrap();
    assert_eq!(no_record.record_lane(), None);
    let playing = apply(PlayLane { lane: l(3) }).unwrap().apply(&RemoveLane { id: l(3) }).unwrap();
    assert_eq!(playing.active(), None);
    assert_eq!(apply(RemoveLane { id: l(9) }), Err(CompingError::NoSuchLane { id: l(9) }));
}

#[test]
fn rename_and_move_a_lane() {
    let renamed = apply(RenameLane {
        id: l(2),
        name: "Best".to_string(),
    })
    .unwrap();
    assert_eq!(renamed.lane(l(2)).unwrap().name, "Best");
    assert_eq!(lane_ids(&apply(MoveLane { id: l(1), to: 2 }).unwrap()), [2, 3, 1]);
    assert_eq!(
        apply(RenameLane {
            id: l(9),
            name: "x".to_string()
        }),
        Err(CompingError::NoSuchLane { id: l(9) })
    );
    assert_eq!(
        apply(MoveLane { id: l(1), to: 3 }),
        Err(CompingError::OutOfRange { to: 3, count: 3 })
    );
    assert_eq!(apply(MoveLane { id: l(9), to: 0 }), Err(CompingError::NoSuchLane { id: l(9) }));
}

#[test]
fn move_a_comp() {
    let two = apply(CreateComp {
        id: c(11),
        name: "C2".to_string(),
    })
    .unwrap();
    let ids = |comping: &Comping| comping.comps().iter().map(|comp| comp.id.0).collect::<std::vec::Vec<_>>();
    assert_eq!(ids(&two), [10, 11]);
    let moved = two.apply(&MoveComp { id: c(11), to: 0 }).unwrap();
    assert_eq!(ids(&moved), [11, 10]);
    assert_eq!(moved.active(), two.active(), "what plays is the same comp");
    assert_eq!(
        two.apply(&MoveComp { id: c(11), to: 2 }),
        Err(CompingError::OutOfRange { to: 2, count: 2 })
    );
    assert_eq!(two.apply(&MoveComp { id: c(9), to: 0 }), Err(CompingError::NoSuchComp { id: c(9) }));
}

#[test]
fn the_record_lane() {
    assert_eq!(apply(SetRecordLane { lane: Some(l(1)) }).unwrap().record_lane(), Some(l(1)));
    assert_eq!(apply(SetRecordLane { lane: None }).unwrap().record_lane(), None);
    assert_eq!(
        apply(SetRecordLane { lane: Some(l(9)) }),
        Err(CompingError::NoSuchLane { id: l(9) })
    );
}

/// Hearing another lane leaves the choice alone, and ends when something
/// is chosen, the lane goes, or it's what is chosen anyway.
#[test]
fn a_lane_auditioned_plays_over_the_choice_until_something_is_chosen() {
    let chosen = apply(PlayLane { lane: l(2) }).unwrap();
    let heard = chosen.apply(&AuditionLane { lane: Some(l(1)) }).unwrap();
    assert_eq!(
        (heard.active(), heard.choice()),
        (Some(Choice::Lane(l(1))), Some(Choice::Lane(l(2))))
    );
    assert_eq!(heard.segments()[0].lane, l(1));
    assert_eq!(heard.apply(&AuditionLane { lane: None }).unwrap(), chosen);
    assert_eq!(
        heard.apply(&AuditionLane { lane: Some(l(2)) }).unwrap(),
        chosen,
        "the lane chosen is no audition"
    );
    assert_eq!(
        heard.apply(&PlayLane { lane: l(1) }).unwrap(),
        apply(PlayLane { lane: l(1) }).unwrap()
    );
    assert_eq!(heard.apply(&SetActiveComp { id: Some(c(10)) }).unwrap(), comping());
    let stepped = heard.apply(&PlayNextLane { back: false }).unwrap();
    assert_eq!(
        (stepped.active(), stepped.auditioned()),
        (Some(Choice::Lane(l(2))), None),
        "from what's heard"
    );
    assert_eq!(heard.apply(&RemoveLane { id: l(1) }).unwrap().active(), Some(Choice::Lane(l(2))));
    assert_eq!(
        chosen.apply(&AuditionLane { lane: Some(l(9)) }),
        Err(CompingError::NoSuchLane { id: l(9) })
    );
}

/// Over a comp too: its areas are silent while a lane is heard.
#[test]
fn a_lane_auditioned_over_a_comp_gives_the_comp_back() {
    let heard = apply(AuditionLane { lane: Some(l(3)) }).unwrap();
    assert_eq!((heard.active_comp(), heard.segments().len()), (None, 1));
    assert_eq!(heard.apply(&AuditionLane { lane: None }).unwrap(), comping());
}

#[test]
fn play_a_lane_and_step_through_them() {
    assert_eq!(apply(PlayLane { lane: l(2) }).unwrap().active(), Some(Choice::Lane(l(2))));
    assert_eq!(apply(PlayLane { lane: l(9) }), Err(CompingError::NoSuchLane { id: l(9) }));
    let first = apply(PlayNextLane { back: false }).unwrap();
    assert_eq!(first.active(), Some(Choice::Lane(l(1))), "from a comp, the first");
    let third = first.apply(&PlayNextLane { back: true }).unwrap();
    assert_eq!(third.active(), Some(Choice::Lane(l(3))), "round the top");
    assert_eq!(
        third.apply(&PlayNextLane { back: false }).unwrap().active(),
        Some(Choice::Lane(l(1)))
    );
    assert_eq!(Comping::default().apply(&PlayNextLane { back: false }), Err(CompingError::NoLanes));
}

// ── comps ───────────────────────────────────────────────────────────────

#[test]
fn create_a_comp_and_it_is_chosen() {
    let made = apply(CreateComp {
        id: c(11),
        name: "C2".to_string(),
    })
    .unwrap();
    assert_eq!(
        (made.active(), made.comp(c(11)).unwrap().areas.len()),
        (Some(Choice::Comp(c(11))), 0)
    );
    assert_eq!(
        apply(CreateComp {
            id: c(10),
            name: "x".to_string()
        }),
        Err(CompingError::CompExists { id: c(10) })
    );
}

#[test]
fn duplicate_rename_and_delete_a_comp() {
    let copy = apply(DuplicateComp {
        id: c(10),
        new_id: c(11),
        name: "C1 copy".to_string(),
    })
    .unwrap();
    assert_eq!((spans(&copy, 11), copy.active()), (spans(&copy, 10), Some(Choice::Comp(c(11)))));
    assert_eq!(
        apply(DuplicateComp {
            id: c(9),
            new_id: c(11),
            name: "x".to_string()
        }),
        Err(CompingError::NoSuchComp { id: c(9) })
    );
    assert_eq!(
        apply(DuplicateComp {
            id: c(10),
            new_id: c(10),
            name: "x".to_string()
        }),
        Err(CompingError::CompExists { id: c(10) })
    );
    let renamed = apply(RenameComp {
        id: c(10),
        name: "Keeper".to_string(),
    })
    .unwrap();
    assert_eq!(renamed.comp(c(10)).unwrap().name, "Keeper");
    let deleted = apply(DeleteComp { id: c(10) }).unwrap();
    assert!(deleted.comps().is_empty() && deleted.active().is_none());
    assert_eq!(apply(DeleteComp { id: c(9) }), Err(CompingError::NoSuchComp { id: c(9) }));
    assert_eq!(
        apply(RenameComp {
            id: c(9),
            name: "x".to_string()
        }),
        Err(CompingError::NoSuchComp { id: c(9) })
    );
}

#[test]
fn set_the_active_comp_or_none() {
    let none = apply(SetActiveComp { id: None }).unwrap();
    assert_eq!(none.active(), None);
    assert_eq!(
        none.apply(&SetActiveComp { id: Some(c(10)) }).unwrap().active(),
        Some(Choice::Comp(c(10)))
    );
    assert_eq!(apply(SetActiveComp { id: Some(c(9)) }), Err(CompingError::NoSuchComp { id: c(9) }));
}

// ── areas ───────────────────────────────────────────────────────────────

#[test]
fn a_swipe_replaces_what_it_covers() {
    let swiped = apply(AddCompArea {
        comp: c(10),
        area: Area::new(3.0, 5.0, l(3)),
    })
    .unwrap();
    assert_eq!(spans(&swiped, 10), [(0.0, 3.0, 1), (3.0, 5.0, 3), (5.0, 8.0, 2)]);
    let inside = apply(AddCompArea {
        comp: c(10),
        area: Area::new(1.0, 2.0, l(3)),
    })
    .unwrap();
    assert_eq!(spans(&inside, 10), [(0.0, 1.0, 1), (1.0, 2.0, 3), (2.0, 4.0, 1), (4.0, 8.0, 2)]);
}

#[test]
fn a_swipe_that_fades_crosses_with_what_it_meets() {
    let fading = |length| Area {
        fade_in: length,
        fade_out: length,
        ..Area::new(3.0, 5.0, l(3))
    };
    let swiped = apply(AddCompArea {
        comp: c(10),
        area: fading(0.01),
    })
    .unwrap();
    let fades: Vec<(f64, f64)> = swiped
        .comp(c(10))
        .unwrap()
        .areas
        .iter()
        .map(|area| (area.fade_in, area.fade_out))
        .collect();
    assert_eq!(fades, [(0.0, 0.01), (0.01, 0.01), (0.01, 0.0)]);
}

/// Where what's left of a take is shorter than the fades, all that meet it
/// fade as short: two takes are never both full where they cross.
#[test]
fn takes_that_cross_fade_alike_however_little_is_left_of_one() {
    let fading = |start, end| Area {
        fade_in: 0.01,
        fade_out: 0.01,
        ..Area::new(start, end, l(3))
    };
    let areas = |spans: &[(f64, f64)]| {
        let swiped = spans.iter().fold(comping(), |comping, (start, end)| {
            let area = fading(*start, *end);
            comping.apply(&AddCompArea { comp: c(10), area }).expect("swipes")
        });
        swiped.comp(c(10)).expect("the comp").areas.clone()
    };
    // 4 ms of take 1 left between two of take 3.
    let left = areas(&[(1.0, 2.0), (2.004, 3.0)]);
    assert_eq!(left.len(), 6);
    for pair in left.windows(2) {
        assert_eq!(pair[0].fade_out, pair[1].fade_in, "{left:?}");
        assert!(pair[0].fade_out > 0.0);
    }
}

/// Whatever was done to a comp, it's the same read back from its parts and
/// made again by its actions, its fades to the bit.
#[test]
fn a_comp_is_kept_exactly_whatever_was_done_to_it() {
    let mut seed = 7_u64;
    let mut dice = |sides: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % sides
    };
    let comp = c(10);
    let mut now = comping();
    let mut unlike = 0;
    for _ in 0..4_000 {
        let areas = now.comp(comp).expect("the comp").areas.len() as u64;
        let index = dice(areas.max(1)) as u32;
        let at = |dice: &mut dyn FnMut(u64) -> u64| dice(8_000) as f64 * 0.001_3;
        let action = match dice(8) {
            0..3 => {
                let start = at(&mut dice);
                let end = start + 0.001 + dice(900) as f64 * 0.001_7;
                let fade = (dice(3) as f64 * 0.005).min((end - start) / 2.0);
                let area = Area {
                    fade_in: fade,
                    fade_out: if dice(4) == 0 { 0.0 } else { fade },
                    ..Area::new(start, end, l(1 + dice(3)))
                };
                AddCompArea { comp, area }
            }
            3 | 4 => MoveCompAreaEdge {
                comp,
                index,
                edge: if dice(2) == 0 { Edge::Start } else { Edge::End },
                to: at(&mut dice),
            },
            5 => SetCompAreaFades {
                comp,
                index,
                fade_in: dice(9) as f64 * 0.001_1,
                fade_out: dice(9) as f64 * 0.001_7,
            },
            6 => SplitCompArea {
                comp,
                index,
                at: at(&mut dice),
            },
            _ => RemoveCompArea { comp, index },
        };
        // One that makes no sense there is refused.
        let Ok(next) = now.apply(&action) else { continue };
        now = next;
        let made = now.comp(comp).expect("the comp");
        unlike += usize::from(made.areas.windows(2).any(|pair| pair[0].fade_out != pair[1].fade_in));
        let read = Comping::from_parts(now.lanes().to_vec(), now.record_lane(), now.comps().to_vec(), now.active());
        assert_eq!(read, now, "after {action:?}");
        let empty = now.apply(&ClearComp { id: comp }).expect("clears");
        let again = made.laying().iter().try_fold(empty, |comping, action| comping.apply(action));
        assert_eq!(again.as_ref(), Ok(&now), "after {action:?}");
    }
    assert!(unlike > 100, "seams with fades that differ were tried: {unlike}");
}

#[test]
fn a_swipe_is_refused_on_a_missing_lane_or_comp_with_no_length_or_fades_that_dont_fit() {
    assert_eq!(
        apply(AddCompArea {
            comp: c(10),
            area: Area::new(1.0, 2.0, l(9))
        }),
        Err(CompingError::NoSuchLane { id: l(9) })
    );
    assert_eq!(
        apply(AddCompArea {
            comp: c(9),
            area: Area::new(1.0, 2.0, l(1))
        }),
        Err(CompingError::NoSuchComp { id: c(9) })
    );
    assert_eq!(
        apply(AddCompArea {
            comp: c(10),
            area: Area::new(2.0, 2.0, l(1))
        }),
        Err(CompingError::EmptyArea { start: 2.0, end: 2.0 })
    );
    let long_fades = Area {
        fade_in: 1.0,
        fade_out: 0.5,
        ..Area::new(1.0, 2.0, l(1))
    };
    assert_eq!(
        apply(AddCompArea {
            comp: c(10),
            area: long_fades
        }),
        Err(CompingError::FadesDontFit {
            fade_in: 1.0,
            fade_out: 0.5
        })
    );
}

#[test]
fn moving_a_shared_edge_moves_both_areas() {
    let moved = apply(MoveCompAreaEdge {
        comp: c(10),
        index: 0,
        edge: Edge::End,
        to: 5.0,
    })
    .unwrap();
    assert_eq!(spans(&moved, 10), [(0.0, 5.0, 1), (5.0, 8.0, 2)]);
    let start = apply(MoveCompAreaEdge {
        comp: c(10),
        index: 1,
        edge: Edge::Start,
        to: 3.0,
    })
    .unwrap();
    assert_eq!(spans(&start, 10), [(0.0, 3.0, 1), (3.0, 8.0, 2)]);
    let outer = apply(MoveCompAreaEdge {
        comp: c(10),
        index: 1,
        edge: Edge::End,
        to: 12.0,
    })
    .unwrap();
    assert_eq!(spans(&outer, 10), [(0.0, 4.0, 1), (4.0, 12.0, 2)]);
}

#[test]
fn moving_an_edge_is_refused_past_the_other_edge_into_a_neighbour_or_off_the_timeline() {
    assert_eq!(
        apply(MoveCompAreaEdge {
            comp: c(10),
            index: 0,
            edge: Edge::Start,
            to: 4.0
        }),
        Err(CompingError::EmptyArea { start: 4.0, end: 4.0 })
    );
    assert_eq!(
        apply(MoveCompAreaEdge {
            comp: c(10),
            index: 0,
            edge: Edge::End,
            to: 8.0
        }),
        Err(CompingError::EmptyArea { start: 8.0, end: 8.0 }),
        "the neighbour sharing the edge would vanish"
    );
    let gap = apply(RemoveCompArea { comp: c(10), index: 1 })
        .unwrap()
        .apply(&AddCompArea {
            comp: c(10),
            area: Area::new(6.0, 8.0, l(2)),
        })
        .unwrap();
    assert_eq!(
        gap.apply(&MoveCompAreaEdge {
            comp: c(10),
            index: 0,
            edge: Edge::End,
            to: 7.0
        }),
        Err(CompingError::AreasOverlap { comp: c(10) })
    );
    assert!(matches!(
        apply(MoveCompAreaEdge {
            comp: c(10),
            index: 0,
            edge: Edge::End,
            to: f64::NAN
        }),
        Err(CompingError::NotATime { .. })
    ));
    assert_eq!(
        apply(MoveCompAreaEdge {
            comp: c(10),
            index: 5,
            edge: Edge::End,
            to: 1.0
        }),
        Err(CompingError::NoSuchArea { comp: c(10), index: 5 })
    );
}

#[test]
fn change_an_area_s_lane() {
    let changed = apply(SetCompAreaLane {
        comp: c(10),
        index: 1,
        lane: l(3),
    })
    .unwrap();
    assert_eq!(spans(&changed, 10), [(0.0, 4.0, 1), (4.0, 8.0, 3)]);
    assert_eq!(
        apply(SetCompAreaLane {
            comp: c(10),
            index: 1,
            lane: l(9)
        }),
        Err(CompingError::NoSuchLane { id: l(9) })
    );
    assert_eq!(
        apply(SetCompAreaLane {
            comp: c(10),
            index: 7,
            lane: l(1)
        }),
        Err(CompingError::NoSuchArea { comp: c(10), index: 7 })
    );
}

#[test]
fn quick_swap_steps_an_area_through_the_lanes_keeping_its_edges_and_fades() {
    let down = apply(SwapCompArea {
        comp: c(10),
        index: 1,
        back: false,
    })
    .unwrap();
    assert_eq!(spans(&down, 10), [(0.0, 4.0, 1), (4.0, 8.0, 3)]);
    let area = down.comp(c(10)).unwrap().areas[1];
    assert_eq!((area.fade_in, area.fade_out), (0.1, 0.0), "the fades stay");
    let round = down
        .apply(&SwapCompArea {
            comp: c(10),
            index: 1,
            back: false,
        })
        .unwrap();
    assert_eq!(spans(&round, 10)[1], (4.0, 8.0, 1), "round the bottom");
    let up = apply(SwapCompArea {
        comp: c(10),
        index: 0,
        back: true,
    })
    .unwrap();
    assert_eq!(spans(&up, 10)[0], (0.0, 4.0, 3), "round the top");
    assert_eq!(
        apply(SwapCompArea {
            comp: c(10),
            index: 7,
            back: false
        }),
        Err(CompingError::NoSuchArea { comp: c(10), index: 7 })
    );
    let alone = Comping::from_parts(
        [Lane::new(l(1), "Take 1")],
        None,
        [Comp {
            areas: vec![Area::new(0.0, 4.0, l(1))],
            ..Comp::new(c(10), "C1")
        }],
        None,
    );
    assert_eq!(
        alone.apply(&SwapCompArea {
            comp: c(10),
            index: 0,
            back: false
        }),
        Err(CompingError::NothingToSwapTo { comp: c(10), index: 0 })
    );
}

#[test]
fn split_then_join_gives_the_area_back() {
    let split = apply(SplitCompArea {
        comp: c(10),
        index: 1,
        at: 6.0,
    })
    .unwrap();
    assert_eq!(spans(&split, 10), [(0.0, 4.0, 1), (4.0, 6.0, 2), (6.0, 8.0, 2)]);
    let areas = &split.comp(c(10)).unwrap().areas;
    assert_eq!((areas[1].fade_in, areas[1].fade_out, areas[2].fade_in), (0.1, 0.0, 0.0));
    let joined = split.apply(&JoinCompAreas { comp: c(10), index: 1 }).unwrap();
    assert_eq!(joined, comping());
}

#[test]
fn split_and_join_are_refused_where_they_make_no_sense() {
    assert_eq!(
        apply(SplitCompArea {
            comp: c(10),
            index: 0,
            at: 4.0
        }),
        Err(CompingError::NotInsideArea { at: 4.0 })
    );
    assert_eq!(
        apply(JoinCompAreas { comp: c(10), index: 0 }),
        Err(CompingError::CantJoin { comp: c(10), index: 0 }),
        "different lanes"
    );
    assert_eq!(
        apply(JoinCompAreas { comp: c(10), index: 1 }),
        Err(CompingError::NoSuchArea { comp: c(10), index: 2 })
    );
    assert_eq!(
        apply(SplitCompArea {
            comp: c(10),
            index: 4,
            at: 1.0
        }),
        Err(CompingError::NoSuchArea { comp: c(10), index: 4 })
    );
}

#[test]
fn remove_an_area_and_clear_a_comp() {
    assert_eq!(
        spans(&apply(RemoveCompArea { comp: c(10), index: 0 }).unwrap(), 10),
        [(4.0, 8.0, 2)]
    );
    assert_eq!(
        apply(RemoveCompArea { comp: c(10), index: 2 }),
        Err(CompingError::NoSuchArea { comp: c(10), index: 2 })
    );
    assert!(spans(&apply(ClearComp { id: c(10) }).unwrap(), 10).is_empty());
    assert_eq!(apply(ClearComp { id: c(9) }), Err(CompingError::NoSuchComp { id: c(9) }));
}

#[test]
fn set_an_area_s_crossfades() {
    let faded = apply(SetCompAreaFades {
        comp: c(10),
        index: 0,
        fade_in: 0.5,
        fade_out: 0.25,
    })
    .unwrap();
    let area = faded.comp(c(10)).unwrap().areas[0];
    assert_eq!((area.fade_in, area.fade_out), (0.5, 0.25));
    assert_eq!(
        apply(SetCompAreaFades {
            comp: c(10),
            index: 0,
            fade_in: 3.0,
            fade_out: 2.0
        }),
        Err(CompingError::FadesDontFit {
            fade_in: 3.0,
            fade_out: 2.0
        })
    );
    assert_eq!(
        apply(SetCompAreaFades {
            comp: c(10),
            index: 0,
            fade_in: -0.1,
            fade_out: 0.0
        }),
        Err(CompingError::FadesDontFit {
            fade_in: -0.1,
            fade_out: 0.0
        })
    );
    assert_eq!(
        apply(SetCompAreaFades {
            comp: c(10),
            index: 9,
            fade_in: 0.0,
            fade_out: 0.0
        }),
        Err(CompingError::NoSuchArea { comp: c(10), index: 9 })
    );
}

#[test]
fn comp_a_whole_lane() {
    let whole = apply(CompWholeLane {
        comp: c(10),
        lane: l(3),
        start: 0.0,
        end: 8.0,
    })
    .unwrap();
    assert_eq!(spans(&whole, 10), [(0.0, 8.0, 3)]);
    assert_eq!(
        apply(CompWholeLane {
            comp: c(10),
            lane: l(9),
            start: 0.0,
            end: 8.0
        }),
        Err(CompingError::NoSuchLane { id: l(9) })
    );
    assert_eq!(
        apply(CompWholeLane {
            comp: c(10),
            lane: l(1),
            start: 8.0,
            end: 0.0
        }),
        Err(CompingError::EmptyArea { start: 8.0, end: 0.0 })
    );
    assert_eq!(
        apply(CompWholeLane {
            comp: c(9),
            lane: l(1),
            start: 0.0,
            end: 1.0
        }),
        Err(CompingError::NoSuchComp { id: c(9) })
    );
}

#[test]
fn from_parts_makes_anything_valid() {
    let tidy = Comping::from_parts(
        [Lane::new(l(1), "a"), Lane::new(l(1), "again"), Lane::new(l(2), "b")],
        Some(l(9)),
        [Comp {
            areas: vec![
                Area::new(0.0, 4.0, l(1)),
                Area::new(2.0, 6.0, l(2)),
                Area::new(1.0, 1.0, l(1)),
                Area::new(7.0, 9.0, l(9)),
                Area {
                    fade_in: 5.0,
                    fade_out: 5.0,
                    ..Area::new(10.0, 12.0, l(1))
                },
            ],
            ..Comp::new(c(1), "c")
        }],
        Some(Choice::Comp(c(9))),
    );
    assert_eq!(lane_ids(&tidy), [1, 2]);
    assert_eq!(spans(&tidy, 1), [(0.0, 2.0, 1), (2.0, 6.0, 2), (10.0, 12.0, 1)]);
    let last = tidy.comp(c(1)).unwrap().areas[2];
    assert_eq!((last.fade_in, last.fade_out), (1.0, 1.0), "fitted, shortened alike");
    assert_eq!((tidy.record_lane(), tidy.active()), (None, None));
}

#[test]
fn json_round_trips() {
    let json = serde_json::to_string(&comping()).unwrap();
    assert_eq!(serde_json::from_str::<Comping>(&json).unwrap(), comping());
    let action: CompingAction =
        serde_json::from_str(r#"{"action": "add_comp_area", "comp": 1, "area": {"start": 2, "end": 4, "lane": 7}}"#).unwrap();
    assert_eq!(
        action,
        AddCompArea {
            comp: c(1),
            area: Area::new(2.0, 4.0, l(7))
        }
    );
}

/// The invariants, whatever anyone does in any order: lane and comp ids
/// are unique; every comp's areas are in time order, have length, don't
/// overlap, take from a lane that exists and have fades that fit; the
/// record lane and the choice name something that exists; the segments
/// are in time order and don't overlap.
#[test]
fn the_invariants_hold_whatever_is_done() {
    let mut seed = 0x853c_49e6_748f_ea9bu64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..300 {
        let mut comping = Comping::default();
        for _ in 0..40 {
            let lane = l(next() % 5);
            let comp = c(next() % 3);
            let (a, b) = ((next() % 20) as f64 / 2.0, (next() % 20) as f64 / 2.0);
            let index = (next() % 4) as u32;
            let action = match next() % 14 {
                0 | 1 => AddLane {
                    lane: Lane::new(lane, "l"),
                    at: None,
                },
                2 => RemoveLane { id: lane },
                3 => MoveLane {
                    id: lane,
                    to: (next() % 4) as u32,
                },
                4 => CreateComp {
                    id: comp,
                    name: "c".to_string(),
                },
                5..=7 => AddCompArea {
                    comp,
                    area: Area {
                        fade_in: 0.25,
                        ..Area::new(a.min(b), a.max(b), lane)
                    },
                },
                8 => MoveCompAreaEdge {
                    comp,
                    index,
                    edge: if next() % 2 == 0 { Edge::Start } else { Edge::End },
                    to: a,
                },
                9 => SplitCompArea { comp, index, at: a },
                10 => JoinCompAreas { comp, index },
                11 => SetCompAreaLane { comp, index, lane },
                13 if next() % 2 == 0 => SwapCompArea {
                    comp,
                    index,
                    back: next() % 2 == 0,
                },
                12 => PlayLane { lane },
                _ => DeleteComp { id: comp },
            };
            if let Ok(after) = comping.apply(&action) {
                comping = after;
            }
            check_invariants(&comping);
        }
    }
}

fn check_invariants(comping: &Comping) {
    let mut lanes: Vec<LaneId> = comping.lanes().iter().map(|lane| lane.id).collect();
    lanes.sort();
    lanes.dedup();
    assert_eq!(lanes.len(), comping.lanes().len(), "lane ids are unique");
    for comp in comping.comps() {
        for area in &comp.areas {
            assert!(area.end > area.start, "{comp:?}");
            assert!(comping.lane(area.lane).is_some(), "{comp:?}");
            assert!(area.fade_in >= 0.0 && area.fade_out >= 0.0 && area.fade_in + area.fade_out <= area.length() + 1e-12);
        }
        for pair in comp.areas.windows(2) {
            assert!(pair[0].end <= pair[1].start, "in order, not overlapping: {comp:?}");
        }
    }
    assert!(comping.record_lane().is_none_or(|lane| comping.lane(lane).is_some()));
    assert!(comping.active().is_none_or(|choice| comping.has(choice)));
    for pair in comping.segments().windows(2) {
        assert!(pair[0].end <= pair[1].start);
    }
}

/// Unbreakable's lead vocal: REAPER's areas overlap by their crossfades, so
/// a swipe leaves a 3.7 ms sliver whose fades, scaled to fit, summed past
/// its length by a rounding and the comp's own rule refused it.
#[test]
fn a_sliver_left_by_a_swipe_keeps_fades_that_fit() {
    let comping = Comping::from_parts(
        [Lane::new(l(1), "1"), Lane::new(l(2), "2")],
        None,
        [Comp {
            areas: vec![
                Area {
                    fade_in: 0.01,
                    fade_out: 0.01,
                    ..Area::new(175.5, 175.513_666_666_666_67, l(1))
                },
                Area {
                    fade_in: 0.01,
                    fade_out: 0.01,
                    ..Area::new(175.503_666_666_666_67, 196.484_791_666_666_67, l(2))
                },
            ],
            ..Comp::new(c(10), "C1")
        }],
        None,
    );
    let comp = comping.comp(c(10)).expect("the comp");
    for area in &comp.areas {
        assert!(area.fade_in + area.fade_out <= area.length(), "{area:?}");
    }
    let rebuilt = comp.areas.iter().try_fold(
        Comping::from_parts([Lane::new(l(1), "1"), Lane::new(l(2), "2")], None, [Comp::new(c(10), "C1")], None),
        |comping, area| comping.apply(&AddCompArea { comp: c(10), area: *area }),
    );
    assert!(rebuilt.is_ok(), "every area the swipe left is one AddCompArea takes: {rebuilt:?}");
}

#[test]
fn an_unused_comp_name_counts_up_past_the_names_taken() {
    let comping = comping();
    assert_eq!(comping.unused_comp_name("Auto"), "Auto");
    let one = apply(CreateComp {
        id: c(11),
        name: "Auto".to_string(),
    })
    .unwrap();
    assert_eq!(one.unused_comp_name("Auto"), "Auto 2");
    let two = one
        .apply(&CreateComp {
            id: c(12),
            name: "Auto 2".to_string(),
        })
        .unwrap();
    assert_eq!(two.unused_comp_name("Auto"), "Auto 3");
}

#[test]
fn areas_go_where_their_lanes_went_and_keep_the_edges_they_share() {
    // Lane 1 plays at half speed; lane 2's take starts 1 s late.
    let moved = comping().retimed(|lane, at| if lane == l(1) { at * 2.0 } else { at + 1.0 });
    let areas: Vec<(f64, f64)> = moved.comps()[0].areas.iter().map(|area| (area.start, area.end)).collect();
    assert_eq!(areas, [(0.0, 5.0), (5.0, 9.0)]);
    assert_eq!(moved.active(), comping().active());
    // One left with nothing goes.
    let squeezed = comping().retimed(|lane, at| if lane == l(1) { at } else { 0.0 });
    assert_eq!(spans(&squeezed, 10), [(0.0, 4.0, 1)]);
}

#[test]
fn a_punch_whose_lane_moved_further_than_the_take_is_still_heard() {
    let area = |start, end, lane| AddCompArea {
        comp: c(10),
        area: Area::new(start, end, l(lane)),
    };
    let actions = [ClearComp { id: c(10) }, area(0.0, 61.0, 1), area(10.0, 12.0, 2)];
    let punched = actions.iter().try_fold(comping(), |comping, action| comping.apply(action)).unwrap();
    // Half the tempo: the take starts at 0 still, the punch on its beat.
    let slower = punched.retimed(|lane, at| if lane == l(2) { at + 10.0 } else { at });
    assert_eq!(spans(&slower, 10), [(0.0, 20.0, 1), (20.0, 22.0, 2), (22.0, 61.0, 1)]);
    // It moves into the take's later part, not all the way through it.
    let near = punched.retimed(|lane, at| if lane == l(2) { at + 1.0 } else { at });
    assert_eq!(spans(&near, 10), [(0.0, 11.0, 1), (11.0, 13.0, 2), (13.0, 61.0, 1)]);
    // Past the end of the comp, nothing is stretched to it.
    let past = punched.retimed(|lane, at| if lane == l(2) { at + 60.0 } else { at });
    assert_eq!(spans(&past, 10), [(0.0, 61.0, 1), (70.0, 72.0, 2)]);
    // A few ms between two lanes is one edge.
    let mics = punched.retimed(|lane, at| if lane == l(2) { at + 0.004 } else { at });
    let areas = &mics.comps()[0].areas;
    assert_eq!((areas[0].end, areas[1].end), (areas[1].start, areas[2].start));
}

#[test]
fn uncrossed_is_the_same_areas_with_hard_edges() {
    let hard = comping().uncrossed();
    let areas = &hard.comps()[0].areas;
    assert!(areas.iter().all(|area| area.fade_in == 0.0 && area.fade_out == 0.0));
    assert_eq!((areas[0].end, areas[1].start), (4.0, 4.0));
}

// ── areas gone along with takes ─────────────────────────────────────────

/// A take on lane 1 from 0 to 10, a punch on lane 2 over it from 4 to 6.
fn punched() -> Comping {
    let areas = vec![
        Area {
            fade_out: 0.01,
            ..Area::new(-1.0, 4.0, l(1))
        },
        Area {
            fade_out: 0.01,
            ..Area::new(4.0, 6.0, l(2))
        },
        Area {
            fade_in: 0.01,
            ..Area::new(6.0, 11.0, l(1))
        },
    ];
    let lanes = [Lane::new(l(1), "Take 1"), Lane::new(l(2), "Take 2")];
    Comping::from_parts(
        lanes,
        None,
        [Comp {
            areas,
            ..Comp::new(c(10), "C1")
        }],
        Some(Choice::Comp(c(10))),
    )
}

fn went(lane: u64, from: f64, until: f64, how: How) -> Went {
    Went {
        lane: l(lane),
        from,
        until,
        how,
        under: false,
    }
}

fn quiet(lane: u64, from: f64, until: f64, how: How) -> Went {
    Went {
        under: true,
        ..went(lane, from, until, how)
    }
}

/// Lane 1 has something from 0 to 10.
fn take_1(lane: LaneId) -> Vec<(f64, f64)> {
    if lane == l(1) { vec![(0.0, 10.0)] } else { vec![] }
}

fn nothing(_: LaneId) -> Vec<(f64, f64)> {
    vec![]
}

#[test]
fn a_punch_moved_is_heard_where_it_landed_and_the_take_under_it_plays_on() {
    let moved = punched().gone_along(&[went(2, 4.0, 6.0, How::Moved(3.0))], take_1);
    assert_eq!(spans(&moved, 10), [(-1.0, 7.0, 1), (7.0, 9.0, 2), (9.0, 11.0, 1)]);
    let areas = &moved.comps()[0].areas;
    // It fades with its neighbours as it did.
    assert_eq!((areas[0].fade_out, areas[1].fade_out, areas[2].fade_in), (0.01, 0.01, 0.01));
    // A little: over where it was.
    let nudged = punched().gone_along(&[went(2, 4.0, 6.0, How::Moved(0.5))], take_1);
    assert_eq!(spans(&nudged, 10), [(-1.0, 4.5, 1), (4.5, 6.5, 2), (6.5, 11.0, 1)]);
}

#[test]
fn a_punch_deleted_leaves_no_hole_and_a_copy_plays_too() {
    let gone = punched().gone_along(&[went(2, 4.0, 6.0, How::Gone)], take_1);
    assert_eq!(spans(&gone, 10), [(-1.0, 11.0, 1)]);
    let copied = punched().gone_along(&[went(2, 4.0, 6.0, How::Copied(16.0))], take_1);
    assert_eq!(spans(&copied, 10), [(-1.0, 4.0, 1), (4.0, 6.0, 2), (6.0, 11.0, 1), (20.0, 22.0, 2)]);
}

#[test]
fn everything_moved_is_as_it_was_later_and_the_quiet_beside_it_hides_nothing() {
    let by = How::Moved(5.0);
    let all = [
        quiet(1, f64::NEG_INFINITY, 0.0, by),
        went(1, 0.0, 10.0, by),
        quiet(1, 10.0, f64::INFINITY, by),
        went(2, 4.0, 6.0, by),
    ];
    let moved = punched().gone_along(&all, nothing);
    assert_eq!(spans(&moved, 10), [(4.0, 9.0, 1), (9.0, 11.0, 2), (11.0, 16.0, 1)]);
    // The take deleted under the punch: only the punch is left.
    let gone = [
        quiet(1, f64::NEG_INFINITY, 0.0, How::Gone),
        went(1, 0.0, 10.0, How::Gone),
        quiet(1, 10.0, f64::INFINITY, How::Gone),
    ];
    assert_eq!(spans(&punched().gone_along(&gone, nothing), 10), [(4.0, 6.0, 2)]);
    // Quiet that would land on the punch leaves it.
    let back = How::Moved(-5.0);
    let beside = [went(1, 0.0, 10.0, back), quiet(1, 10.0, f64::INFINITY, back)];
    let moved = punched().gone_along(&beside, nothing);
    assert_eq!(spans(&moved, 10), [(-5.0, -1.0, 1), (-1.0, 0.0, 1), (1.0, 5.0, 1), (5.0, 6.0, 2)]);
}

#[test]
fn the_take_under_a_punch_nudged_leaves_no_hole_beside_it() {
    let nudged = punched().gone_along(&[went(1, 0.0, 10.0, How::Moved(0.1))], |lane| {
        if lane == l(1) { vec![(0.1, 10.1)] } else { vec![(4.0, 6.0)] }
    });
    let areas = spans(&nudged, 10);
    let (last, punch) = (areas[areas.len() - 1], areas[areas.len() - 2]);
    assert_eq!((punch.1, punch.2, last.0, last.2), (6.0, 2, 6.0, 1), "{areas:?}");
}

#[test]
fn a_punch_past_the_end_deleted_brings_back_the_take_as_far_as_it_goes() {
    let clear = punched()
        .apply(&CompWholeLane {
            comp: c(10),
            lane: l(1),
            start: -1.0,
            end: 11.0,
        })
        .unwrap();
    let past = clear
        .apply(&AddCompArea {
            comp: c(10),
            area: Area::new(8.0, 13.0, l(2)),
        })
        .unwrap();
    let gone = past.gone_along(&[went(2, 8.0, 12.0, How::Gone), quiet(2, 12.0, f64::INFINITY, How::Gone)], take_1);
    assert_eq!(spans(&gone, 10), [(-1.0, 10.0, 1)]);
}

#[test]
fn one_of_two_takes_in_an_area_nudged_leaves_it_one_area() {
    let one = comping()
        .apply(&CompWholeLane {
            comp: c(10),
            lane: l(1),
            start: 0.0,
            end: 20.0,
        })
        .unwrap();
    let nudged = one.gone_along(&[went(1, 0.0, 10.0, How::Moved(0.01))], |_| vec![(0.01, 20.0)]);
    assert_eq!(spans(&nudged, 10), [(0.0, 20.0, 1)]);
}

#[test]
fn the_actions_between_two_compings_make_the_one_of_the_other() {
    let moved = punched().gone_along(&[went(2, 4.0, 6.0, How::Moved(3.0))], take_1);
    let actions = punched().areas_as(&moved);
    let made = actions.iter().try_fold(punched(), |comping, action| comping.apply(action)).unwrap();
    assert_eq!(made, moved);
    assert_eq!(moved.areas_as(&moved), []);
}
