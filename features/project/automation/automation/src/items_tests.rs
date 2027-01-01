extern crate std;
use std::{string::ToString, vec, vec::Vec};

use crate::{
    AutomationItemAction::*,
    by_section::{SectionFacts, SectionValue, kind_of, picks, plan, pooled, ramps, traits},
    *,
};
use curve::Shape;

const PAN: EnvelopeId = EnvelopeId(1);
const MUTE: EnvelopeId = EnvelopeId(2);

/// A pan envelope from −1 at 0 to 1 at 10, and a mute envelope.
fn automation() -> Automation {
    let mut pan = Envelope::new(PAN, Target::Pan(track::TrackId(1)));
    pan.points = vec![Point::new(0.0, -1.0), Point::new(10.0, 1.0)];
    Automation::from_envelopes([pan, Envelope::new(MUTE, Target::Mute(track::TrackId(1)))])
}

fn pool(id: u64, value: f64) -> Pool {
    Pool {
        id: PoolId(id),
        length: 2.0,
        points: vec![Point::new(0.0, value), Point::new(2.0, value)],
    }
}

fn item(id: u64, envelope: EnvelopeId, pool: u64, at: f64) -> AutomationItem {
    AutomationItem::new(AutomationItemId(id), envelope, PoolId(pool), at, 2.0)
}

/// Pool 7 holding pan at 0.5, as an item on pan from 4 to 6.
fn items() -> AutomationItems {
    let auto = automation();
    AutomationItems::default()
        .apply(&auto, &AddPool { pool: pool(7, 0.5) })
        .unwrap()
        .apply(
            &auto,
            &AddAutomationItem {
                item: item(1, PAN, 7, 4.0),
            },
        )
        .unwrap()
}

fn pan_at(items: &AutomationItems, at: f64) -> Option<f64> {
    items.value_at(automation().get(PAN).unwrap(), at)
}

#[test]
fn an_item_plays_its_pool_over_its_span_and_the_envelope_plays_elsewhere() {
    let items = items();
    assert_eq!(pan_at(&items, 5.0), Some(0.5));
    assert_eq!(pan_at(&items, 2.5), Some(-0.5));
    assert!(
        (pan_at(&items, 6.0).unwrap() - 0.2).abs() < 1e-9,
        "an item holds its start, not its end"
    );
}

/// The old Studio's rule: where two items overlap, the one starting later
/// plays, and the one under it comes back at its end.
#[test]
fn a_later_item_is_on_top() {
    let auto = automation();
    let flat = |id, value| Pool {
        id: PoolId(id),
        length: 1.0,
        points: vec![Point::new(0.0, value)],
    };
    let mut items = AutomationItems::default();
    for (pool, at, length) in [(flat(8, 0.3), 1.0, 4.0), (flat(9, 0.9), 2.0, 1.0)] {
        let item = AutomationItem::new(AutomationItemId(pool.id.0), PAN, pool.id, at, length);
        items = items
            .apply(&auto, &AddPool { pool })
            .and_then(|items| items.apply(&auto, &AddAutomationItem { item }))
            .unwrap();
    }
    for (at, plays) in [(1.5, 0.3), (2.0, 0.9), (2.5, 0.9), (3.5, 0.3)] {
        assert_eq!(pan_at(&items, at), Some(plays), "at {at}");
    }
}

#[test]
fn a_long_item_loops_its_curve_unless_told_not_to() {
    let auto = automation();
    let ramp = Pool {
        id: PoolId(8),
        length: 1.0,
        points: vec![Point::new(0.0, 0.0), Point::new(1.0, 1.0)],
    };
    let looped = AutomationItems::default()
        .apply(&auto, &AddPool { pool: ramp })
        .unwrap()
        .apply(
            &auto,
            &AddAutomationItem {
                item: AutomationItem {
                    length: 3.0,
                    ..item(2, PAN, 8, 0.0)
                },
            },
        )
        .unwrap();
    assert_eq!(pan_at(&looped, 1.5), Some(0.5));
    let held = looped
        .apply(
            &auto,
            &SetAutomationItemLoops {
                id: AutomationItemId(2),
                loops: false,
            },
        )
        .unwrap();
    assert_eq!(pan_at(&held, 1.5), Some(1.0));
}

#[test]
fn add_pool_is_refused_for_a_taken_id_no_length_or_points_out_of_order() {
    let auto = automation();
    assert_eq!(
        items().apply(&auto, &AddPool { pool: pool(7, 0.0) }),
        Err(AutomationItemError::PoolExists { id: PoolId(7) })
    );
    assert!(matches!(
        items().apply(
            &auto,
            &AddPool {
                pool: Pool {
                    length: 0.0,
                    ..pool(9, 0.0)
                }
            }
        ),
        Err(AutomationItemError::NoLength { .. })
    ));
    let backwards = Pool {
        points: vec![Point::new(1.0, 0.0), Point::new(0.0, 0.0)],
        ..pool(9, 0.0)
    };
    assert_eq!(
        items().apply(&auto, &AddPool { pool: backwards }),
        Err(AutomationItemError::Point(AutomationError::OutOfOrder))
    );
}

#[test]
fn set_pool_points_changes_every_item_of_it() {
    let auto = automation();
    let two = items()
        .apply(
            &auto,
            &AddAutomationItem {
                item: item(2, PAN, 7, 8.0),
            },
        )
        .unwrap();
    let changed = two
        .apply(
            &auto,
            &SetPoolPoints {
                pool: PoolId(7),
                points: vec![Point::new(0.0, -0.25)],
            },
        )
        .unwrap();
    assert_eq!((pan_at(&changed, 5.0), pan_at(&changed, 9.0)), (Some(-0.25), Some(-0.25)));
}

#[test]
fn set_pool_points_is_refused_out_of_any_envelopes_range() {
    assert_eq!(
        items().apply(
            &automation(),
            &SetPoolPoints {
                pool: PoolId(7),
                points: vec![Point::new(0.0, 3.0)]
            }
        ),
        Err(AutomationItemError::Point(AutomationError::ValueOutOfRange { value: 3.0 }))
    );
    assert_eq!(
        items().apply(
            &automation(),
            &SetPoolPoints {
                pool: PoolId(9),
                points: vec![]
            }
        ),
        Err(AutomationItemError::NoSuchPool { id: PoolId(9) })
    );
}

#[test]
fn a_curve_next_to_nothing_long_is_laid_down_in_a_bounded_time() {
    let auto = automation();
    for combine in [Combine::Replace, Combine::Add] {
        for (length, transition) in [(1e-20, 0.0), (1e-9, 1.0)] {
            let items = AutomationItems::default()
                .apply(
                    &auto,
                    &AddPool {
                        pool: Pool {
                            length,
                            points: vec![Point::new(0.0, 0.5)],
                            ..pool(7, 0.5)
                        },
                    },
                )
                .and_then(|items| {
                    items.apply(
                        &auto,
                        &AddAutomationItem {
                            item: AutomationItem {
                                transition,
                                combine,
                                ..item(1, PAN, 7, 4.0)
                            },
                        },
                    )
                })
                .unwrap();
            assert!(flatten(auto.get(PAN).unwrap(), &items).len() <= MOST_POINTS);
        }
    }
}

#[test]
fn set_pool_length() {
    let longer = items()
        .apply(
            &automation(),
            &SetPoolLength {
                pool: PoolId(7),
                length: 4.0,
            },
        )
        .unwrap();
    assert_eq!(longer.pool(PoolId(7)).unwrap().length, 4.0);
    assert!(matches!(
        items().apply(
            &automation(),
            &SetPoolLength {
                pool: PoolId(7),
                length: -1.0
            }
        ),
        Err(AutomationItemError::NoLength { .. })
    ));
}

#[test]
fn remove_pool_is_refused_while_an_item_plays_it() {
    assert_eq!(
        items().apply(&automation(), &RemovePool { pool: PoolId(7) }),
        Err(AutomationItemError::PoolInUse { id: PoolId(7) })
    );
    let emptied = items()
        .apply(&automation(), &RemoveAutomationItem { id: AutomationItemId(1) })
        .unwrap();
    assert!(emptied.apply(&automation(), &RemovePool { pool: PoolId(7) }).unwrap().is_empty());
}

#[test]
fn add_automation_item_is_refused_without_its_pool_envelope_or_span_or_out_of_range() {
    let auto = automation();
    assert_eq!(
        items().apply(
            &auto,
            &AddAutomationItem {
                item: item(1, PAN, 7, 0.0)
            }
        ),
        Err(AutomationItemError::ItemExists { id: AutomationItemId(1) })
    );
    assert_eq!(
        items().apply(
            &auto,
            &AddAutomationItem {
                item: item(2, PAN, 9, 0.0)
            }
        ),
        Err(AutomationItemError::NoSuchPool { id: PoolId(9) })
    );
    assert_eq!(
        items().apply(
            &auto,
            &AddAutomationItem {
                item: item(2, EnvelopeId(5), 7, 0.0)
            }
        ),
        Err(AutomationItemError::Point(AutomationError::NoSuchEnvelope { id: EnvelopeId(5) }))
    );
    assert!(matches!(
        items().apply(
            &auto,
            &AddAutomationItem {
                item: AutomationItem {
                    length: 0.0,
                    ..item(2, PAN, 7, 0.0)
                }
            }
        ),
        Err(AutomationItemError::NoLength { .. })
    ));
    // Mute is 0 or 1: a pan pool's 0.5 fits, −1 wouldn't.
    let negative = items().apply(&auto, &AddPool { pool: pool(8, -1.0) }).unwrap();
    assert_eq!(
        negative.apply(
            &auto,
            &AddAutomationItem {
                item: item(2, MUTE, 8, 0.0)
            }
        ),
        Err(AutomationItemError::Point(AutomationError::ValueOutOfRange { value: -1.0 }))
    );
}

#[test]
fn move_and_bound_an_item() {
    let auto = automation();
    let moved = items()
        .apply(
            &auto,
            &MoveAutomationItem {
                id: AutomationItemId(1),
                at: 0.0,
            },
        )
        .unwrap();
    assert_eq!(pan_at(&moved, 1.0), Some(0.5));
    let bounded = items()
        .apply(
            &auto,
            &SetAutomationItemBounds {
                id: AutomationItemId(1),
                at: 4.0,
                length: 1.0,
                offset: 0.5,
            },
        )
        .unwrap();
    assert_eq!(pan_at(&bounded, 4.5), Some(0.5));
    assert!(
        (pan_at(&bounded, 5.5).unwrap() - 0.1).abs() < 1e-9,
        "past its new end the envelope plays"
    );
    assert_eq!(
        items().apply(
            &auto,
            &MoveAutomationItem {
                id: AutomationItemId(9),
                at: 0.0
            }
        ),
        Err(AutomationItemError::NoSuchItem { id: AutomationItemId(9) })
    );
    assert!(
        items()
            .apply(
                &auto,
                &SetAutomationItemBounds {
                    id: AutomationItemId(1),
                    at: 4.0,
                    length: 1.0,
                    offset: -1.0
                }
            )
            .is_err()
    );
}

#[test]
fn remove_automation_item_and_a_removed_envelope_takes_its_items() {
    let auto = automation();
    assert!(
        items()
            .apply(&auto, &RemoveAutomationItem { id: AutomationItemId(1) })
            .unwrap()
            .items()
            .is_empty()
    );
    assert!(items().apply(&auto, &RemoveAutomationItem { id: AutomationItemId(4) }).is_err());
    assert!(items().retain_envelopes(|id| id != PAN).items().is_empty());
}

#[test]
fn a_fresh_items_curve_is_what_the_envelope_plays_there() {
    let pan = automation().get(PAN).unwrap().clone();
    let curve = curve_between(&pan, 2.5, 5.0);
    assert_eq!(curve.iter().map(|p| (p.at, p.value)).collect::<Vec<_>>(), [(0.0, -0.5), (2.5, 0.0)]);
}

#[test]
fn an_item_begun_inside_a_step_steps_on() {
    let mut pan = automation().get(PAN).unwrap().clone();
    for point in &mut pan.points {
        point.shape = curve::Shape::Square;
    }
    let at = pan.points[0].at + 0.01;
    assert_eq!(curve_between(&pan, at, at + 0.5)[0].shape, curve::Shape::Square);
}

#[test]
fn from_parts_drops_items_of_pools_that_arent_there() {
    let items = AutomationItems::from_parts([pool(7, 0.5)], [item(1, PAN, 7, 0.0), item(2, PAN, 8, 0.0), item(1, PAN, 7, 3.0)]);
    assert_eq!(items.items().iter().map(|i| i.id.0).collect::<Vec<_>>(), [1]);
}

fn section(name: &str, start: f64, level_db: f64, sung: f64) -> SectionFacts {
    SectionFacts {
        name: name.to_string(),
        start,
        end: start + 8.0,
        level_db,
        sung,
    }
}

/// Verse quiet and sung, chorus loud and sung, solo loud and played.
fn song() -> Vec<SectionFacts> {
    vec![
        section("VS 1", 0.0, -20.0, 0.8),
        section("CH 1", 8.0, -10.0, 0.9),
        section("SOLO", 16.0, -11.0, 0.0),
        section("CH 2", 24.0, -10.0, 0.9),
    ]
}

#[test]
fn sections_are_picked_by_name_kind_or_content() {
    let t = traits(&song());
    assert_eq!(
        t.iter().map(|t| (t.loud, t.vocal)).collect::<Vec<_>>(),
        [(false, true), (true, true), (true, false), (true, true)]
    );
    assert_eq!(kind_of("VS 1B"), "VS");
    assert!(picks("ch", "CH 2", t[3]) && picks("CH 2", "CH 2", t[3]) && !picks("CH 1", "CH 2", t[3]));
    assert!(picks("loud instrumental", "SOLO", t[2]) && !picks("loud instrumental", "CH 1", t[1]));
    assert!(!picks("  ", "SOLO", t[2]) && !picks("louder", "SOLO", t[2]));
}

#[test]
fn the_plan_takes_the_first_value_that_picks_each_section() {
    let values = [
        SectionValue {
            section: "CH".to_string(),
            value: 0.8,
        },
        SectionValue {
            section: "loud".to_string(),
            value: 0.6,
        },
    ];
    let planned = plan(&song(), &values, 0.2);
    assert_eq!(
        planned.iter().map(|s| (s.value, s.picked_by.as_str())).collect::<Vec<_>>(),
        [(0.2, ""), (0.8, "CH"), (0.6, "loud"), (0.8, "CH")]
    );
}

#[test]
fn ramps_end_as_each_section_starts_and_a_switch_steps() {
    let values = [SectionValue {
        section: "CH".to_string(),
        value: 1.0,
    }];
    let planned = plan(&song(), &values, 0.0);
    let points = ramps(&planned, 1.0, false, |_| 0.5);
    let at: Vec<(f64, f64)> = points.iter().map(|p| (p.at, p.value)).collect();
    assert_eq!(
        at,
        [
            (0.0, 0.0),
            (7.5, 0.0),
            (8.0, 1.0),
            (15.5, 1.0),
            (16.0, 0.0),
            (23.5, 0.0),
            (24.0, 1.0),
            (32.0, 1.0)
        ]
    );
    assert_eq!(points[1].shape, Shape::SlowStartEnd);
    let stepped = ramps(&planned, 1.0, true, |_| 0.5);
    assert_eq!(stepped[1].at, 8.0, "a switch changes on the downbeat");
}

#[test]
fn pooled_makes_one_pool_per_pick_and_an_item_per_section() {
    let values = [SectionValue {
        section: "CH".to_string(),
        value: 1.0,
    }];
    let mut next = 100;
    let made = pooled(&plan(&song(), &values, 0.0), PAN, 0.0, || {
        next += 1;
        next
    });
    assert_eq!(made.pools.len(), 1);
    assert_eq!(
        made.items.iter().map(|i| (i.at, i.pool)).collect::<Vec<_>>(),
        [(8.0, made.pools[0].id), (24.0, made.pools[0].id)]
    );
    assert_eq!(
        made.points.iter().map(|p| (p.at, p.value)).collect::<Vec<_>>(),
        [(0.0, 0.0), (32.0, 0.0)]
    );
    let items = AutomationItems::from_parts(made.pools, made.items);
    assert_eq!(items.value_at(automation().get(PAN).unwrap(), 25.0), Some(1.0));
}

#[test]
fn item_actions_read_as_json() {
    let action: AutomationItemAction = serde_json::from_str(r#"{"action": "move_automation_item", "id": 4, "at": 12.0}"#).unwrap();
    assert_eq!(
        action,
        MoveAutomationItem {
            id: AutomationItemId(4),
            at: 12.0
        }
    );
    let item: AutomationItem = serde_json::from_str(r#"{"id": 1, "envelope": 1, "pool": 7, "at": 0.0, "length": 2.0}"#).unwrap();
    assert!(item.loops, "items loop unless told not to");
    assert!(item_action_schema().as_object().is_some());
}

// ── automation items heard and edited (automation 06, #1099) ─────────────

mod heard {
    use super::*;
    use curve::Wave;

    use crate::generate::{Generator, generate};

    /// Pool 8: pan from −1 to 1 over 1 s; an item of it on pan from 2 to 6.
    fn ramped() -> AutomationItems {
        let auto = automation();
        AutomationItems::default()
            .apply(
                &auto,
                &AddPool {
                    pool: Pool {
                        id: PoolId(8),
                        length: 1.0,
                        points: vec![Point::new(0.0, -1.0), Point::new(1.0, 1.0)],
                    },
                },
            )
            .unwrap()
            .apply(
                &auto,
                &AddAutomationItem {
                    item: AutomationItem::new(AutomationItemId(1), PAN, PoolId(8), 2.0, 4.0),
                },
            )
            .unwrap()
    }

    fn pan(items: &AutomationItems) -> Envelope {
        let _ = items;
        automation().get(PAN).unwrap().clone()
    }

    fn close(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() < 1e-9)
    }

    #[test]
    fn an_item_loops_and_its_rate_stretches_it() {
        let items = ramped();
        assert!(close(items.value_at(&pan(&items), 2.5), 0.0), "half way through the first loop");
        assert!(close(items.value_at(&pan(&items), 3.5), 0.0), "and the second");
        let fast = items
            .apply(
                &automation(),
                &SetAutomationItemRate {
                    id: AutomationItemId(1),
                    rate: 2.0,
                },
            )
            .unwrap();
        assert!(
            close(fast.value_at(&pan(&fast), 2.25), 0.0),
            "twice as fast: half way at a quarter second"
        );
        assert_eq!(
            items.apply(
                &automation(),
                &SetAutomationItemRate {
                    id: AutomationItemId(1),
                    rate: 0.0
                }
            ),
            Err(AutomationItemError::RateOutOfRange { rate: 0.0 })
        );
    }

    #[test]
    fn baseline_and_amplitude_place_the_curve_along_the_range() {
        let items = ramped();
        // Pan −1..1: the ramp's top half only (baseline 0.5, amplitude 0.5) goes 0 to 1.
        let levelled = items
            .apply(
                &automation(),
                &SetAutomationItemLevel {
                    id: AutomationItemId(1),
                    baseline: 0.5,
                    amplitude: 0.5,
                },
            )
            .unwrap();
        assert!(close(levelled.value_at(&pan(&levelled), 2.0), 0.0));
        assert!(close(levelled.value_at(&pan(&levelled), 2.999_999_999), 1.0 - 1e-9));
        // Turned over: baseline 1, amplitude −1.
        let over = items
            .apply(
                &automation(),
                &SetAutomationItemLevel {
                    id: AutomationItemId(1),
                    baseline: 1.0,
                    amplitude: -1.0,
                },
            )
            .unwrap();
        assert!(close(over.value_at(&pan(&over), 2.0), 1.0));
        assert_eq!(
            items.apply(
                &automation(),
                &SetAutomationItemLevel {
                    id: AutomationItemId(1),
                    baseline: 2.0,
                    amplitude: 1.0
                }
            ),
            Err(AutomationItemError::LevelOutOfRange {
                baseline: 2.0,
                amplitude: 1.0
            })
        );
    }

    #[test]
    fn an_additive_item_rides_on_the_envelope_and_a_muted_one_lets_it_through() {
        let items = ramped()
            .apply(
                &automation(),
                &SetAutomationItemCombine {
                    id: AutomationItemId(1),
                    combine: Combine::Add,
                },
            )
            .unwrap();
        // At 2.5 the envelope is −0.5 and the item 0 (the middle): it adds nothing.
        assert!(close(items.value_at(&pan(&items), 2.5), -0.5));
        // At 2.75 the item is 0.5: −0.45 + 0.5.
        assert!(close(items.value_at(&pan(&items), 2.75), 0.05));
        let muted = items
            .apply(
                &automation(),
                &SetAutomationItemMuted {
                    id: AutomationItemId(1),
                    muted: true,
                },
            )
            .unwrap();
        assert!(close(muted.value_at(&pan(&muted), 2.75), -0.45), "the envelope's own");
    }

    #[test]
    fn editing_one_instance_changes_every_instance_of_its_pool_and_unpool_makes_it_independent() {
        let auto = automation();
        let two = ramped()
            .apply(
                &auto,
                &DuplicateAutomationItem {
                    id: AutomationItemId(1),
                    at: 7.0,
                    new_id: AutomationItemId(2),
                    new_pool: None,
                },
            )
            .unwrap();
        let edited = two
            .apply(
                &auto,
                &SetPoolPoints {
                    pool: PoolId(8),
                    points: vec![Point::new(0.0, 0.25)],
                },
            )
            .unwrap();
        assert!(
            close(edited.value_at(&pan(&edited), 2.5), 0.25) && close(edited.value_at(&pan(&edited), 7.5), 0.25),
            "both follow"
        );
        let own = two
            .apply(
                &auto,
                &Unpool {
                    id: AutomationItemId(2),
                    new_pool: PoolId(9),
                },
            )
            .unwrap();
        let edited = own
            .apply(
                &auto,
                &SetPoolPoints {
                    pool: PoolId(8),
                    points: vec![Point::new(0.0, 0.25)],
                },
            )
            .unwrap();
        assert!(close(edited.value_at(&pan(&edited), 2.5), 0.25));
        assert!(
            close(edited.value_at(&pan(&edited), 7.5), 0.0),
            "the unpooled one keeps its own curve"
        );
        assert_eq!(
            two.apply(
                &auto,
                &Unpool {
                    id: AutomationItemId(2),
                    new_pool: PoolId(8)
                }
            ),
            Err(AutomationItemError::PoolExists { id: PoolId(8) })
        );
        // A copy with its own pool at once.
        let copied = ramped()
            .apply(
                &auto,
                &DuplicateAutomationItem {
                    id: AutomationItemId(1),
                    at: 7.0,
                    new_id: AutomationItemId(2),
                    new_pool: Some(PoolId(10)),
                },
            )
            .unwrap();
        assert_eq!(copied.item(AutomationItemId(2)).unwrap().pool, PoolId(10));
    }

    #[test]
    fn a_split_goes_on_where_the_first_part_stops() {
        let auto = automation();
        let split = ramped()
            .apply(
                &auto,
                &SplitAutomationItem {
                    id: AutomationItemId(1),
                    at: 3.25,
                    new_id: AutomationItemId(2),
                },
            )
            .unwrap();
        for at in [2.0, 2.5, 3.0, 3.25, 3.6, 5.9] {
            assert!(
                close(split.value_at(&pan(&split), at), ramped().value_at(&pan(&split), at).unwrap()),
                "at {at}"
            );
        }
        assert_eq!(
            ramped().apply(
                &auto,
                &SplitAutomationItem {
                    id: AutomationItemId(1),
                    at: 9.0,
                    new_id: AutomationItemId(2)
                }
            ),
            Err(AutomationItemError::NotInside { at: 9.0 })
        );
    }

    #[test]
    fn an_item_moves_to_another_envelope_only_where_its_curve_fits() {
        let auto = automation();
        // Pool 8 runs −1 to 1: a mute envelope takes 0 to 1 only.
        assert!(matches!(
            ramped().apply(
                &auto,
                &MoveAutomationItemToEnvelope {
                    id: AutomationItemId(1),
                    envelope: MUTE
                }
            ),
            Err(AutomationItemError::Point(AutomationError::ValueOutOfRange { .. }))
        ));
        let quiet = ramped()
            .apply(
                &auto,
                &SetPoolPoints {
                    pool: PoolId(8),
                    points: vec![Point::new(0.0, 1.0)],
                },
            )
            .unwrap();
        let moved = quiet
            .apply(
                &auto,
                &MoveAutomationItemToEnvelope {
                    id: AutomationItemId(1),
                    envelope: MUTE,
                },
            )
            .unwrap();
        assert_eq!(moved.item(AutomationItemId(1)).unwrap().envelope, MUTE);
    }

    #[test]
    fn a_generated_sine_of_four_cycles_is_these_points() {
        let points = generate(
            &Generator {
                wave: Wave::Sine,
                cycles: 4,
                phase: 0.0,
                skew: 0.0,
            },
            4.0,
        )
        .unwrap();
        assert_eq!(points.len(), 65, "16 a cycle, and the end");
        let at = |t: f64| curve::value_at(&points, t).unwrap();
        assert!(
            (at(0.0) - 0.5).abs() < 1e-12 && (at(0.25) - 1.0).abs() < 1e-12 && (at(0.75)).abs() < 1e-12 && (at(4.0) - 0.5).abs() < 1e-12
        );
        assert!((at(3.25) - 1.0).abs() < 1e-12, "the fourth cycle's top");
        let triangle = generate(
            &Generator {
                wave: Wave::Triangle,
                cycles: 2,
                phase: 0.0,
                skew: 0.5,
            },
            2.0,
        )
        .unwrap();
        assert_eq!(
            triangle.iter().map(|p| (p.at, p.value)).collect::<Vec<_>>(),
            [(0.0, 0.0), (0.75, 1.0), (1.0, 0.0), (1.75, 1.0), (2.0, 0.0)]
        );
        let square = generate(
            &Generator {
                wave: Wave::Square,
                cycles: 1,
                phase: 0.0,
                skew: 0.0,
            },
            1.0,
        )
        .unwrap();
        assert_eq!(
            square.iter().map(|p| (p.at, p.value, p.shape)).collect::<Vec<_>>(),
            [(0.0, 1.0, Shape::Square), (0.5, 0.0, Shape::Square), (1.0, 0.0, Shape::Linear)]
        );
        let steps = generate(
            &Generator {
                wave: Wave::Steps { values: vec![0.25, 0.75] },
                cycles: 3,
                phase: 0.0,
                skew: 0.0,
            },
            3.0,
        )
        .unwrap();
        assert_eq!(steps.iter().map(|p| p.value).collect::<Vec<_>>(), [0.25, 0.75, 0.25, 0.25]);
        let random = Generator {
            wave: Wave::Random { seed: 7 },
            cycles: 8,
            phase: 0.0,
            skew: 0.0,
        };
        assert_eq!(generate(&random, 1.0), generate(&random, 1.0), "the same seed, the same values");
        assert!(generate(&random, 1.0).unwrap().iter().all(|p| (0.0..=1.0).contains(&p.value)));
        assert_eq!(
            generate(
                &Generator {
                    wave: Wave::Sine,
                    cycles: 0,
                    phase: 0.0,
                    skew: 0.0
                },
                1.0
            ),
            Err(crate::generate::GeneratorError::NoCycles)
        );
    }

    #[test]
    fn generating_a_pool_makes_or_replaces_its_curve() {
        let auto = automation();
        let made = AutomationItems::default()
            .apply(
                &auto,
                &GeneratePool {
                    pool: PoolId(3),
                    generator: Generator {
                        wave: Wave::SawUp,
                        cycles: 2,
                        phase: 0.0,
                        skew: 0.0,
                    },
                    length: 2.0,
                },
            )
            .unwrap();
        assert_eq!(made.pool(PoolId(3)).unwrap().points.len(), 5);
        // On a pan item, 0 to 1 fits; on the mute, too.
        let replaced = ramped()
            .apply(
                &auto,
                &GeneratePool {
                    pool: PoolId(8),
                    generator: Generator {
                        wave: Wave::Triangle,
                        cycles: 1,
                        phase: 0.0,
                        skew: 0.0,
                    },
                    length: 1.0,
                },
            )
            .unwrap();
        assert!(close(replaced.value_at(&pan(&replaced), 2.5), 1.0));
    }

    /// The point list the engine plays is the definition at every time.
    #[test]
    fn flattening_plays_exactly_what_value_at_says() {
        let auto = automation();
        let pan = auto.get(PAN).unwrap();
        let cases = [
            ramped(),
            ramped()
                .apply(
                    &auto,
                    &SetAutomationItemRate {
                        id: AutomationItemId(1),
                        rate: 1.5,
                    },
                )
                .unwrap(),
            ramped()
                .apply(
                    &auto,
                    &SetAutomationItemLevel {
                        id: AutomationItemId(1),
                        baseline: 0.25,
                        amplitude: 0.5,
                    },
                )
                .unwrap(),
            ramped()
                .apply(
                    &auto,
                    &SetAutomationItemBounds {
                        id: AutomationItemId(1),
                        at: 2.0,
                        length: 4.0,
                        offset: 0.3,
                    },
                )
                .unwrap(),
            ramped()
                .apply(
                    &auto,
                    &DuplicateAutomationItem {
                        id: AutomationItemId(1),
                        at: 4.5,
                        new_id: AutomationItemId(2),
                        new_pool: None,
                    },
                )
                .unwrap(),
            ramped()
                .apply(
                    &auto,
                    &SetAutomationItemMuted {
                        id: AutomationItemId(1),
                        muted: true,
                    },
                )
                .unwrap(),
            ramped()
                .apply(
                    &auto,
                    &SetAutomationItemLoops {
                        id: AutomationItemId(1),
                        loops: false,
                    },
                )
                .unwrap(),
            // Crossed into and out of over REAPER's 12 ms transition.
            AutomationItems::default()
                .apply(
                    &auto,
                    &AddPool {
                        pool: Pool {
                            id: PoolId(8),
                            length: 1.0,
                            points: vec![Point::new(0.0, -1.0), Point::new(0.6, 1.0)],
                        },
                    },
                )
                .unwrap()
                .apply(
                    &auto,
                    &AddAutomationItem {
                        item: AutomationItem {
                            transition: 0.012,
                            ..AutomationItem::new(AutomationItemId(1), PAN, PoolId(8), 2.0, 4.0)
                        },
                    },
                )
                .unwrap(),
        ];
        for (n, items) in cases.iter().enumerate() {
            let flat = flatten(pan, items);
            let mut at = -1.0;
            while at < 12.0 {
                let (want, got) = (items.value_at(pan, at).unwrap(), curve::value_at(&flat, at).unwrap());
                assert!((want - got).abs() < 1e-9, "case {n} at {at}: {want} against {got}");
                at += 0.001_3;
            }
        }
    }

    /// An additive item is followed at its grain: within a grain's travel of
    /// the sum (here 0.2 + 2 a second, so 0.02), away from its jumps (the
    /// loops' wraps and its edges, each smoothed over one grain).
    #[test]
    fn an_additive_item_flattens_within_its_grain() {
        let auto = automation();
        let pan = auto.get(PAN).unwrap();
        let items = ramped()
            .apply(
                &auto,
                &SetAutomationItemCombine {
                    id: AutomationItemId(1),
                    combine: Combine::Add,
                },
            )
            .unwrap();
        let flat = flatten(pan, &items);
        let jumps: [f64; 5] = [2.0, 3.0, 4.0, 5.0, 6.0];
        let mut at: f64 = 0.0;
        while at < 10.0 {
            if jumps.iter().all(|jump| (at - jump).abs() > ADDED_GRAIN) {
                let (want, got) = (items.value_at(pan, at).unwrap(), curve::value_at(&flat, at).unwrap());
                assert!((want - got).abs() <= 0.02, "at {at}: {want} against {got}");
            }
            at += 0.001_7;
        }
    }
}
