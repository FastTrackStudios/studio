//! "Only here" (`over.rs`): what a part set plays, what is read back out of
//! the ride, and what leaves one alone.

extern crate std;
use std::{vec, vec::Vec};

use curve::Point;

use super::*;
use crate::follow::{ItemMove, follow};

const GUITARS: TrackId = TrackId(5);

fn trim() -> Address {
    Address::new(Holder::Track(GUITARS.0), strip::TRIM_VOLUME)
}

fn presence() -> Address {
    Address::new(Holder::Slot(40), "band.3.gain")
}

fn part(from: f64, to: f64, value: impl Into<Option<f64>>) -> Part {
    Part {
        from,
        to,
        value: value.into(),
    }
}

fn set(automation: &Automation, address: Address, rest: f64, parts: Vec<Part>) -> Automation {
    let rides = vec![Over {
        address,
        rest,
        step: false,
        parts,
    }];
    automation.apply(&AutomationAction::SetOver { rides }).expect("it is set")
}

fn trimmed(parts: Vec<Part>) -> Automation {
    set(&Automation::default(), trim(), 1.0, parts)
}

fn ride(automation: &Automation) -> &Envelope {
    automation.on(&trim()).expect("there is a ride")
}

fn at(automation: &Automation, seconds: f64) -> f64 {
    ride(automation).value_at(seconds).expect("it has points")
}

fn over(automation: &Automation, from: f64, to: f64) -> Option<f64> {
    ride(automation).parts().expect("it is written in parts").over(Span { from, to })
}

fn points(envelope: &Envelope) -> Vec<(f64, f64)> {
    let near = |seconds: f64| (seconds * 1e6).round() / 1e6;
    envelope.points.iter().map(|point| (near(point.at), point.value)).collect()
}

#[test]
fn a_part_has_its_level_just_before_its_first_beat_and_the_rest_keeps_its_own() {
    let song = trimmed(vec![part(10.0, 20.0, 1.5)]);
    assert_eq!(points(ride(&song)), [(9.915, 1.0), (9.975, 1.5), (19.915, 1.5), (19.975, 1.0)]);
    for (seconds, level) in [
        (0.0, 1.0),
        (9.9, 1.0),
        (9.98, 1.5),
        (15.0, 1.5),
        (19.9, 1.5),
        (20.0, 1.0),
        (300.0, 1.0),
    ] {
        assert_eq!(at(&song, seconds), level, "at {seconds} s");
    }
    assert!(
        ride(&song)
            .point_ids
            .iter()
            .all(|id| ride(&song).author_of(*id) == Author::Sections)
    );
    assert!(!ride(&song).visible, "no lane opens for it");
}

/// An effect takes a new value once a block at worst: it has longer.
#[test]
fn an_effects_parameter_takes_longer_to_get_there() {
    let song = set(&Automation::default(), presence(), 0.5, vec![part(10.0, 20.0, 0.75)]);
    let ride = song.on(&presence()).unwrap();
    assert_eq!(points(ride), [(9.825, 0.5), (9.975, 0.75), (19.825, 0.75), (19.975, 0.5)]);
}

#[test]
fn a_part_set_again_is_set_and_not_added_and_its_points_stay_themselves() {
    let once = trimmed(vec![part(10.0, 20.0, 1.5)]);
    let twice = set(&once, trim(), 1.0, vec![part(10.0, 20.0, 1.2)]);
    assert_eq!(over(&twice, 10.0, 20.0), Some(1.2));
    assert_eq!(ride(&twice).points.len(), 4);
    assert_eq!(ride(&twice).point_ids, ride(&once).point_ids);
}

#[test]
fn parts_that_touch_go_straight_from_one_value_to_the_next() {
    let song = trimmed(vec![part(10.0, 20.0, 1.5), part(20.0, 30.0, 0.5)]);
    assert_eq!(
        points(ride(&song)),
        [
            (9.915, 1.0),
            (9.975, 1.5),
            (19.915, 1.5),
            (19.975, 0.5),
            (29.915, 0.5),
            (29.975, 1.0)
        ]
    );
    // Set one at a time, and the other way round: the same ride.
    let other = set(&trimmed(vec![part(20.0, 30.0, 0.5)]), trim(), 1.0, vec![part(10.0, 20.0, 1.5)]);
    assert_eq!(points(ride(&other)), points(ride(&song)));
    // One taken away leaves the other as if it had been alone.
    let left = set(&song, trim(), 1.0, vec![part(10.0, 20.0, None)]);
    assert_eq!(points(ride(&left)), points(ride(&trimmed(vec![part(20.0, 30.0, 0.5)]))));
}

#[test]
fn two_parts_of_one_value_are_still_two() {
    let song = trimmed(vec![part(10.0, 20.0, 1.5), part(20.0, 30.0, 1.5)]);
    assert_eq!((over(&song, 10.0, 20.0), over(&song, 20.0, 30.0)), (Some(1.5), Some(1.5)));
    let left = set(&song, trim(), 1.0, vec![part(20.0, 30.0, None)]);
    assert_eq!((over(&left, 10.0, 20.0), over(&left, 20.0, 30.0)), (Some(1.5), None));
}

#[test]
fn the_last_part_taken_away_takes_the_ride_with_it() {
    let song = trimmed(vec![part(10.0, 20.0, 1.5)]);
    for back in [None, Some(1.0)] {
        assert!(set(&song, trim(), 1.0, vec![part(10.0, 20.0, back)]).is_empty(), "{back:?}");
    }
    // One whose lane somebody opened keeps it, with nothing on it.
    let id = ride(&song).id;
    let shown = song.apply(&AutomationAction::ShowEnvelope { id, visible: true }).unwrap();
    let left = set(&shown, trim(), 1.0, vec![part(10.0, 20.0, None)]);
    assert_eq!(ride(&left).points, []);
}

#[test]
fn a_part_the_song_begins_with_is_there_from_its_first_sample() {
    let song = trimmed(vec![part(0.0, 8.0, 0.5)]);
    assert_eq!(points(ride(&song)), [(0.0, 0.5), (7.915, 0.5), (7.975, 1.0)]);
    assert_eq!((over(&song, 0.0, 8.0), over(&song, 8.0, 16.0)), (Some(0.5), None));
}

/// However short the parts and the gaps between them: in time order, each
/// at its value in its middle, at rest in the gaps' middles, and read back
/// as they were set.
#[test]
fn any_parts_play_as_set_and_are_read_back() {
    for address in [trim(), presence()] {
        for length in [0.02, 0.05, 0.2, 1.0, 30.0] {
            for gap in [0.0, 0.01, 0.1, 5.0] {
                for start in [0.0, 0.01, 0.1, 12.0] {
                    // One over before its first beat could be heard has no place.
                    if start + length < 2.0 * LEAD {
                        continue;
                    }
                    let values = [0.2, 0.9, 0.4];
                    let parts: Vec<Part> = (0..3u8)
                        .map(|n| start + f64::from(n) * (length + gap))
                        .zip(values)
                        .map(|(from, value)| part(from, from + length, value))
                        .collect();
                    let song = set(&Automation::default(), address.clone(), 0.6, parts.clone());
                    let ride = song.on(&address).unwrap();
                    let which = std::format!("{address:?}: {length} s, {gap} s apart, from {start} s");
                    assert!(
                        ride.points.windows(2).all(|pair| pair[0].at <= pair[1].at),
                        "{which}: {:?}",
                        ride.points
                    );
                    let read = ride.parts().unwrap_or_else(|| panic!("{which}: {:?}", ride.points));
                    assert_eq!(read.rest, 0.6, "{which}");
                    assert_eq!(read.held.len(), 3, "{which}: {read:?}");
                    for (read, set) in read.held.iter().zip(&parts) {
                        assert_eq!(Some(read.value), set.value, "{which}");
                        assert!((read.to - set.to).abs() < 1e-9, "{which}: {read:?} {set:?}");
                        assert!((read.from - set.from).abs() <= LEAD + 1e-9, "{which}: {read:?} {set:?}");
                    }
                }
            }
        }
    }
}

/// A switch comes on as the ramps beside it begin, and goes off when they
/// have ended.
#[test]
fn a_switch_changes_at_once_around_the_ramps_beside_it() {
    let on = Address::new(Holder::Slot(40), "band.3.on");
    let switch = Over {
        address: on.clone(),
        rest: 0.0,
        step: true,
        parts: vec![part(10.0, 20.0, 1.0)],
    };
    let song = Automation::default()
        .apply(&AutomationAction::SetOver { rides: vec![switch] })
        .unwrap();
    let ride = song.on(&on).unwrap();
    assert_eq!(points(ride), [(9.825, 0.0), (9.825, 1.0), (19.975, 1.0), (19.975, 0.0)]);
    let read = ride.parts().unwrap();
    assert!(read.step);
    assert!(
        (read.held[0].from - 10.0).abs() < 1e-9 && (read.held[0].to - 20.0).abs() < 1e-9,
        "{read:?}"
    );
    // A strip's mute is one without being told, and has no ramps to wait for.
    let mute = Address::new(Holder::Track(5), strip::MUTE);
    let song = set(&Automation::default(), mute.clone(), 0.0, vec![part(10.0, 20.0, 1.0)]);
    assert_eq!(
        points(song.on(&mute).unwrap()),
        [(9.975, 0.0), (9.975, 1.0), (19.975, 1.0), (19.975, 0.0)]
    );
}

/// Whose a ride is goes by who wrote its points, never by how it looks.
#[test]
fn a_ride_made_by_hand_is_left_alone_however_flat_it_is() {
    let ours = trimmed(vec![part(10.0, 20.0, 1.5)]);
    let by_hand = Automation::from_envelopes([Envelope {
        authors: Default::default(),
        ..ride(&ours).clone()
    }]);
    assert_eq!(ride(&by_hand).points, ride(&ours).points);
    assert_eq!(ride(&by_hand).parts(), None);
    let mut unmarked = ride(&by_hand).clone();
    unmarked.point_ids.clear();
    assert_eq!(unmarked.parts(), None);
    let more = AutomationAction::SetOver {
        rides: vec![Over::one(trim(), 1.0, Span { from: 30.0, to: 40.0 }, Some(0.5))],
    };
    assert_eq!(by_hand.apply(&more), Err(AutomationError::RiddenByHand { id: ride(&ours).id }));
    // Nor is ours once somebody has put a point of their own on it.
    let id = ride(&ours).id;
    let touched = ours
        .apply(&AutomationAction::AddPoint {
            id,
            point: Point::new(15.0, 1.5),
        })
        .unwrap();
    assert_eq!(touched.apply(&more), Err(AutomationError::RiddenByHand { id }));
    // A leveler's, too, is its own.
    let leveled = Automation::from_envelopes([Envelope {
        authors: ride(&ours).point_ids.iter().map(|id| (*id, Author::Leveler)).collect(),
        ..ride(&ours).clone()
    }]);
    assert_eq!(ride(&leveled).parts(), None);
}

#[test]
fn one_switched_off_plays_again_once_a_part_is_set() {
    let song = trimmed(vec![part(10.0, 20.0, 1.5)]);
    let id = ride(&song).id;
    let off = song.apply(&AutomationAction::SetEnvelopeBypassed { id, bypassed: true }).unwrap();
    assert!(!ride(&set(&off, trim(), 1.0, vec![part(10.0, 20.0, 1.2)])).bypassed);
}

#[test]
fn a_part_that_cannot_be_is_refused_and_nothing_changes() {
    let refused = |parts: Vec<Part>| {
        let rides = vec![Over {
            address: trim(),
            rest: 1.0,
            step: false,
            parts,
        }];
        Automation::default().apply(&AutomationAction::SetOver { rides }).unwrap_err()
    };
    assert_eq!(
        refused(vec![part(10.0, 20.0, 9.0)]),
        AutomationError::ValueOutOfRange { value: 9.0 }
    );
    assert_eq!(
        refused(vec![part(20.0, 10.0, 1.5)]),
        AutomationError::BackwardsRange { from: 20.0, to: 10.0 }
    );
    assert_eq!(
        refused(vec![part(10.0, 10.0, 1.5)]),
        AutomationError::BackwardsRange { from: 10.0, to: 10.0 }
    );
}

#[test]
fn time_put_in_moves_what_follows_and_grows_what_it_is_put_into() {
    let song = trimmed(vec![part(10.0, 20.0, 1.5), part(30.0, 40.0, 0.5)]);
    let id = ride(&song).id;
    let opened = |from: f64| song.apply(&AutomationAction::ShiftSpan { id, from, by: 5.0 }).unwrap();
    let same = |a: &Automation, parts: Vec<Part>| assert_eq!(points(ride(a)), points(ride(&trimmed(parts))));
    same(&opened(25.0), vec![part(10.0, 20.0, 1.5), part(35.0, 45.0, 0.5)]);
    // Right where one begins: it moves, whole. Right where one ends: it grows with the region.
    same(&opened(30.0), vec![part(10.0, 20.0, 1.5), part(35.0, 45.0, 0.5)]);
    same(&opened(20.0), vec![part(10.0, 25.0, 1.5), part(35.0, 45.0, 0.5)]);
    same(&opened(12.0), vec![part(10.0, 25.0, 1.5), part(35.0, 45.0, 0.5)]);
    assert!(ride(&opened(12.0)).parts().is_some(), "still written in parts");
}

#[test]
fn time_taken_out_takes_its_part_and_closes_up() {
    let song = trimmed(vec![part(10.0, 20.0, 1.5), part(30.0, 40.0, 0.5)]);
    let id = ride(&song).id;
    let cut = |from: f64, to: f64, close: bool| {
        let span = Span { from, to };
        song.apply(&AutomationAction::CutSpan { id, span, close }).unwrap()
    };
    let same = |a: &Automation, parts: Vec<Part>| assert_eq!(points(ride(a)), points(ride(&trimmed(parts))));
    same(&cut(10.0, 20.0, true), vec![part(20.0, 30.0, 0.5)]);
    same(&cut(10.0, 20.0, false), vec![part(30.0, 40.0, 0.5)]);
    same(&cut(12.0, 15.0, true), vec![part(10.0, 17.0, 1.5), part(27.0, 37.0, 0.5)]);
    same(&cut(15.0, 35.0, true), vec![part(10.0, 15.0, 1.5), part(15.0, 20.0, 0.5)]);
    let pulled = song.apply(&AutomationAction::ShiftSpan { id, from: 20.0, by: -10.0 }).unwrap();
    same(&pulled, vec![part(10.0, 20.0, 1.5), part(20.0, 30.0, 0.5)]);
}

/// A recording moved within its section doesn't take the section's level
/// with it; a ride by hand under it goes, as it always did.
#[test]
fn a_sections_level_stays_when_a_recording_in_it_is_moved() {
    let moved = ItemMove {
        from_track: GUITARS.0,
        span: Span { from: 9.0, to: 21.0 },
        to_track: GUITARS.0,
        by: 0.5,
        copy: false,
    };
    let ours = trimmed(vec![part(10.0, 20.0, 1.5)]);
    assert_eq!(follow(&ours, &moved).actions, []);
    let by_hand = Automation::from_envelopes([Envelope {
        authors: Default::default(),
        ..ride(&ours).clone()
    }]);
    assert!(!follow(&by_hand, &moved).actions.is_empty());
}

#[test]
fn it_is_said_in_json_as_simply_as_it_is_meant() {
    let action: AutomationAction = serde_json::from_str(
        r#"{"action": "set_over", "rides": [{
            "address": {"holder": {"track": 5}, "parameter": "trim_volume"}, "rest": 1.0,
            "parts": [{"from": 10.0, "to": 20.0, "value": 1.5}, {"from": 30.0, "to": 40.0}]
        }]}"#,
    )
    .unwrap();
    let AutomationAction::SetOver { rides } = &action else {
        panic!("{action:?}")
    };
    assert_eq!(rides[0].parts, [part(10.0, 20.0, 1.5), part(30.0, 40.0, None)]);
    assert_eq!(
        serde_json::from_value::<AutomationAction>(serde_json::to_value(&action).unwrap()).unwrap(),
        action
    );
}

#[test]
fn carrying_a_ride_cannot_introduce_a_new_level_or_invalid_time() {
    let song = trimmed(vec![part(10.0, 20.0, 1.5)]);
    let carry = |to, value| {
        song.apply(&AutomationAction::CarryOver {
            rides: vec![Carried {
                id: ride(&song).id,
                held: vec![Held { from: 5.0, to, value }],
            }],
        })
    };
    assert_eq!(carry(15.0, 1.2), Err(AutomationError::ValueOutOfRange { value: 1.2 }));
    assert!(matches!(carry(f64::INFINITY, 1.5), Err(AutomationError::BackwardsRange { .. })));
    assert_eq!(over(&carry(15.0, 1.5).unwrap(), 5.0, 15.0), Some(1.5));
}
