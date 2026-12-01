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
    Pool { id: PoolId(id), length: 2.0, points: vec![Point::new(0.0, value), Point::new(2.0, value)] }
}

fn item(id: u64, envelope: EnvelopeId, pool: u64, at: f64) -> AutomationItem {
    AutomationItem { id: AutomationItemId(id), envelope, pool: PoolId(pool), at, length: 2.0, offset: 0.0, loops: true }
}

/// Pool 7 holding pan at 0.5, as an item on pan from 4 to 6.
fn items() -> AutomationItems {
    let auto = automation();
    AutomationItems::default()
        .apply(&auto, &AddPool { pool: pool(7, 0.5) })
        .unwrap()
        .apply(&auto, &AddAutomationItem { item: item(1, PAN, 7, 4.0) })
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
    assert!((pan_at(&items, 6.0).unwrap() - 0.2).abs() < 1e-9, "an item holds its start, not its end");
}

#[test]
fn a_long_item_loops_its_curve_unless_told_not_to() {
    let auto = automation();
    let ramp = Pool { id: PoolId(8), length: 1.0, points: vec![Point::new(0.0, 0.0), Point::new(1.0, 1.0)] };
    let looped = AutomationItems::default()
        .apply(&auto, &AddPool { pool: ramp })
        .unwrap()
        .apply(&auto, &AddAutomationItem { item: AutomationItem { length: 3.0, ..item(2, PAN, 8, 0.0) } })
        .unwrap();
    assert_eq!(pan_at(&looped, 1.5), Some(0.5));
    let held = looped.apply(&auto, &SetAutomationItemLoops { id: AutomationItemId(2), loops: false }).unwrap();
    assert_eq!(pan_at(&held, 1.5), Some(1.0));
}

#[test]
fn add_pool_is_refused_for_a_taken_id_no_length_or_points_out_of_order() {
    let auto = automation();
    assert_eq!(items().apply(&auto, &AddPool { pool: pool(7, 0.0) }), Err(AutomationItemError::PoolExists { id: PoolId(7) }));
    assert!(matches!(
        items().apply(&auto, &AddPool { pool: Pool { length: 0.0, ..pool(9, 0.0) } }),
        Err(AutomationItemError::NoLength { .. })
    ));
    let backwards = Pool { points: vec![Point::new(1.0, 0.0), Point::new(0.0, 0.0)], ..pool(9, 0.0) };
    assert_eq!(items().apply(&auto, &AddPool { pool: backwards }), Err(AutomationItemError::Point(AutomationError::OutOfOrder)));
}

#[test]
fn set_pool_points_changes_every_item_of_it() {
    let auto = automation();
    let two = items().apply(&auto, &AddAutomationItem { item: item(2, PAN, 7, 8.0) }).unwrap();
    let changed = two.apply(&auto, &SetPoolPoints { pool: PoolId(7), points: vec![Point::new(0.0, -0.25)] }).unwrap();
    assert_eq!((pan_at(&changed, 5.0), pan_at(&changed, 9.0)), (Some(-0.25), Some(-0.25)));
}

#[test]
fn set_pool_points_is_refused_out_of_any_envelopes_range() {
    assert_eq!(
        items().apply(&automation(), &SetPoolPoints { pool: PoolId(7), points: vec![Point::new(0.0, 3.0)] }),
        Err(AutomationItemError::Point(AutomationError::ValueOutOfRange { value: 3.0 }))
    );
    assert_eq!(
        items().apply(&automation(), &SetPoolPoints { pool: PoolId(9), points: vec![] }),
        Err(AutomationItemError::NoSuchPool { id: PoolId(9) })
    );
}

#[test]
fn set_pool_length() {
    let longer = items().apply(&automation(), &SetPoolLength { pool: PoolId(7), length: 4.0 }).unwrap();
    assert_eq!(longer.pool(PoolId(7)).unwrap().length, 4.0);
    assert!(matches!(
        items().apply(&automation(), &SetPoolLength { pool: PoolId(7), length: -1.0 }),
        Err(AutomationItemError::NoLength { .. })
    ));
}

#[test]
fn remove_pool_is_refused_while_an_item_plays_it() {
    assert_eq!(items().apply(&automation(), &RemovePool { pool: PoolId(7) }), Err(AutomationItemError::PoolInUse { id: PoolId(7) }));
    let emptied = items().apply(&automation(), &RemoveAutomationItem { id: AutomationItemId(1) }).unwrap();
    assert!(emptied.apply(&automation(), &RemovePool { pool: PoolId(7) }).unwrap().is_empty());
}

#[test]
fn add_automation_item_is_refused_without_its_pool_envelope_or_span_or_out_of_range() {
    let auto = automation();
    assert_eq!(items().apply(&auto, &AddAutomationItem { item: item(1, PAN, 7, 0.0) }), Err(AutomationItemError::ItemExists { id: AutomationItemId(1) }));
    assert_eq!(items().apply(&auto, &AddAutomationItem { item: item(2, PAN, 9, 0.0) }), Err(AutomationItemError::NoSuchPool { id: PoolId(9) }));
    assert_eq!(
        items().apply(&auto, &AddAutomationItem { item: item(2, EnvelopeId(5), 7, 0.0) }),
        Err(AutomationItemError::Point(AutomationError::NoSuchEnvelope { id: EnvelopeId(5) }))
    );
    assert!(matches!(
        items().apply(&auto, &AddAutomationItem { item: AutomationItem { length: 0.0, ..item(2, PAN, 7, 0.0) } }),
        Err(AutomationItemError::NoLength { .. })
    ));
    // Mute is 0 or 1: a pan pool's 0.5 fits, −1 wouldn't.
    let negative = items().apply(&auto, &AddPool { pool: pool(8, -1.0) }).unwrap();
    assert_eq!(
        negative.apply(&auto, &AddAutomationItem { item: item(2, MUTE, 8, 0.0) }),
        Err(AutomationItemError::Point(AutomationError::ValueOutOfRange { value: -1.0 }))
    );
}

#[test]
fn move_and_bound_an_item() {
    let auto = automation();
    let moved = items().apply(&auto, &MoveAutomationItem { id: AutomationItemId(1), at: 0.0 }).unwrap();
    assert_eq!(pan_at(&moved, 1.0), Some(0.5));
    let bounded = items()
        .apply(&auto, &SetAutomationItemBounds { id: AutomationItemId(1), at: 4.0, length: 1.0, offset: 0.5 })
        .unwrap();
    assert_eq!(pan_at(&bounded, 4.5), Some(0.5));
    assert!((pan_at(&bounded, 5.5).unwrap() - 0.1).abs() < 1e-9, "past its new end the envelope plays");
    assert_eq!(
        items().apply(&auto, &MoveAutomationItem { id: AutomationItemId(9), at: 0.0 }),
        Err(AutomationItemError::NoSuchItem { id: AutomationItemId(9) })
    );
    assert!(items().apply(&auto, &SetAutomationItemBounds { id: AutomationItemId(1), at: 4.0, length: 1.0, offset: -1.0 }).is_err());
}

#[test]
fn remove_automation_item_and_a_removed_envelope_takes_its_items() {
    let auto = automation();
    assert!(items().apply(&auto, &RemoveAutomationItem { id: AutomationItemId(1) }).unwrap().items().is_empty());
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
fn from_parts_drops_items_of_pools_that_arent_there() {
    let items = AutomationItems::from_parts([pool(7, 0.5)], [item(1, PAN, 7, 0.0), item(2, PAN, 8, 0.0), item(1, PAN, 7, 3.0)]);
    assert_eq!(items.items().iter().map(|i| i.id.0).collect::<Vec<_>>(), [1]);
}

fn section(name: &str, start: f64, level_db: f64, sung: f64) -> SectionFacts {
    SectionFacts { name: name.to_string(), start, end: start + 8.0, level_db, sung }
}

/// Verse quiet and sung, chorus loud and sung, solo loud and played.
fn song() -> Vec<SectionFacts> {
    vec![section("VS 1", 0.0, -20.0, 0.8), section("CH 1", 8.0, -10.0, 0.9), section("SOLO", 16.0, -11.0, 0.0), section("CH 2", 24.0, -10.0, 0.9)]
}

#[test]
fn sections_are_picked_by_name_kind_or_content() {
    let t = traits(&song());
    assert_eq!(t.iter().map(|t| (t.loud, t.vocal)).collect::<Vec<_>>(), [(false, true), (true, true), (true, false), (true, true)]);
    assert_eq!(kind_of("VS 1B"), "VS");
    assert!(picks("ch", "CH 2", t[3]) && picks("CH 2", "CH 2", t[3]) && !picks("CH 1", "CH 2", t[3]));
    assert!(picks("loud instrumental", "SOLO", t[2]) && !picks("loud instrumental", "CH 1", t[1]));
    assert!(!picks("  ", "SOLO", t[2]) && !picks("louder", "SOLO", t[2]));
}

#[test]
fn the_plan_takes_the_first_value_that_picks_each_section() {
    let values = [SectionValue { section: "CH".to_string(), value: 0.8 }, SectionValue { section: "loud".to_string(), value: 0.6 }];
    let planned = plan(&song(), &values, 0.2);
    assert_eq!(planned.iter().map(|s| (s.value, s.picked_by.as_str())).collect::<Vec<_>>(), [(0.2, ""), (0.8, "CH"), (0.6, "loud"), (0.8, "CH")]);
}

#[test]
fn ramps_end_as_each_section_starts_and_a_switch_steps() {
    let values = [SectionValue { section: "CH".to_string(), value: 1.0 }];
    let planned = plan(&song(), &values, 0.0);
    let points = ramps(&planned, 1.0, false, |_| 0.5);
    let at: Vec<(f64, f64)> = points.iter().map(|p| (p.at, p.value)).collect();
    assert_eq!(at, [(0.0, 0.0), (7.5, 0.0), (8.0, 1.0), (15.5, 1.0), (16.0, 0.0), (23.5, 0.0), (24.0, 1.0), (32.0, 1.0)]);
    assert_eq!(points[1].shape, Shape::SlowStartEnd);
    let stepped = ramps(&planned, 1.0, true, |_| 0.5);
    assert_eq!(stepped[1].at, 8.0, "a switch changes on the downbeat");
}

#[test]
fn pooled_makes_one_pool_per_pick_and_an_item_per_section() {
    let values = [SectionValue { section: "CH".to_string(), value: 1.0 }];
    let mut next = 100;
    let made = pooled(&plan(&song(), &values, 0.0), PAN, 0.0, || {
        next += 1;
        next
    });
    assert_eq!(made.pools.len(), 1);
    assert_eq!(made.items.iter().map(|i| (i.at, i.pool)).collect::<Vec<_>>(), [(8.0, made.pools[0].id), (24.0, made.pools[0].id)]);
    assert_eq!(made.points.iter().map(|p| (p.at, p.value)).collect::<Vec<_>>(), [(0.0, 0.0), (32.0, 0.0)]);
    let items = AutomationItems::from_parts(made.pools, made.items);
    assert_eq!(items.value_at(automation().get(PAN).unwrap(), 25.0), Some(1.0));
}

#[test]
fn item_actions_read_as_json() {
    let action: AutomationItemAction = serde_json::from_str(r#"{"action": "move_automation_item", "id": 4, "at": 12.0}"#).unwrap();
    assert_eq!(action, MoveAutomationItem { id: AutomationItemId(4), at: 12.0 });
    let item: AutomationItem = serde_json::from_str(r#"{"id": 1, "envelope": 1, "pool": 7, "at": 0.0, "length": 2.0}"#).unwrap();
    assert!(item.loops, "items loop unless told not to");
    assert!(item_action_schema().as_object().is_some());
}
