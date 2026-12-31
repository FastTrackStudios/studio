//! Items' volume rides as their track's one gain lane: old Studio's tests
//! of it (`tests/dawproject_overlap.rs` and the DAWproject half of
//! `tests/composite_envelope.rs` at `6985ad98f`), by their names. A song
//! here has one volume envelope an item, what the old one's several came
//! to; an item whose envelope isn't its volume is the old "ambiguous" one.

use automation::{Envelope, EnvelopeId, Mode, ModeOwner, OwnedMode, Target};
use curve::Point;
use interchange::dawproject::ExpressionType;
use item::ItemId;
use mixer::Strip;
use track::TrackId;

use super::*;
use crate::What;

fn ride(id: u64, target: Target, points: &[(f64, f64)]) -> Envelope {
    Envelope {
        points: points.iter().map(|(at, value)| Point::new(*at, *value)).collect(),
        ..Envelope::new(EnvelopeId(id), target.address())
    }
}

/// Items at each `(position, length)`, ducked to `value` for a second.
fn track_of_items(items: &[(f64, f64, f64)]) -> ProjectState {
    let numbered = || (1..).zip(items);
    song(numbered().map(|(id, (at, length, _))| audio(id, *at, *length)).collect(), |parts| {
        let rides = numbered().map(|(id, (.., value))| ride(id, Target::ItemVolume(ItemId(id)), &[(0.0, *value), (1.0, *value)]));
        parts.envelopes = rides.collect();
    })
}

#[test]
fn overlapping_items_do_not_produce_an_interleaved_lane() {
    let project = track_of_items(&[(0.0, 4.0, 0.2), (3.0, 4.0, 0.8)]);
    assert_eq!(lanes(&project), Vec::<Vec<(f64, f64)>>::new());
    let said = written(&project).not_written;
    assert!(said.iter().any(|entry| entry.what == What::OverlappingRides), "{said:?}");
}

#[test]
fn a_gap_between_items_does_not_inherit_the_previous_value() {
    let lanes = lanes(&track_of_items(&[(0.0, 2.0, 0.2), (4.0, 2.0, 0.9)]));
    assert_eq!(lanes, [[(0.0, 0.2), (1.0, 0.2), (2.0, 1.0), (4.0, 0.9), (5.0, 0.9), (6.0, 1.0)]]);
}

#[test]
fn the_last_item_returns_to_unity_at_its_end() {
    let lanes = lanes(&track_of_items(&[(0.0, 3.0, 0.4)]));
    assert_eq!(lanes[0].last(), Some(&(3.0, 1.0)));
}

#[test]
fn abutting_items_do_not_collide_at_the_seam() {
    let lanes = lanes(&track_of_items(&[(0.0, 2.0, 0.2), (2.0, 2.0, 0.9)]));
    let seam: Vec<_> = lanes[0].iter().filter(|(at, _)| *at == 2.0).collect();
    assert_eq!(seam, [&(2.0, 0.9)]);
}

#[test]
fn an_item_without_a_ride_cannot_make_a_track_overlap() {
    let project = song(vec![audio(1, 0.0, 2.0), audio(2, 1.0, 2.0)], |parts| {
        parts.envelopes = vec![ride(1, Target::ItemVolume(ItemId(1)), &[(0.0, 0.3)])];
    });
    let lanes = lanes(&project);
    assert_eq!(lanes.len(), 1);
    assert_eq!(lanes[0][0], (0.0, 0.3));
}

#[test]
fn dawproject_carries_the_composite_too() {
    let project = song(vec![audio(1, 0.0, 4.0)], |parts| {
        parts.envelopes = vec![ride(1, Target::ItemVolume(ItemId(1)), &[(1.0, 0.25), (2.0, 0.81)])];
    });
    let file = read(&written(&project));
    let arrangement = file.arrangement.expect("an arrangement");
    let automation: Vec<_> = arrangement
        .lanes
        .iter()
        .filter_map(|lane| match &lane.content {
            LaneContent::Automation(points) => Some(points),
            _ => None,
        })
        .collect();
    assert_eq!(automation.len(), 1);
    assert_eq!(automation[0].target.expression, Some(ExpressionType::Gain));
    let values: Vec<f64> = automation[0].points.iter().map(|point| point.value).collect();
    assert_eq!(values, [0.25, 0.81, 1.0]);
}

#[test]
fn an_ambiguous_item_sends_no_automation_rather_than_a_guess() {
    let project = song(vec![audio(1, 0.0, 4.0)], |parts| {
        parts.envelopes = vec![ride(1, Target::ItemPitch(ItemId(1)), &[(1.0, 0.5)])];
    });
    assert_eq!(lanes(&project), Vec::<Vec<(f64, f64)>>::new());
    let said = written(&project).not_written;
    assert!(said.iter().any(|entry| entry.what == What::Envelopes { count: 1 }), "{said:?}");
}

#[test]
fn item_envelope_times_become_absolute_on_the_timeline() {
    let project = song(vec![audio(1, 5.0, 4.0)], |parts| {
        parts.envelopes = vec![ride(1, Target::ItemVolume(ItemId(1)), &[(0.0, 1.0), (2.0, 0.5)])];
    });
    assert_eq!(lanes(&project), [[(5.0, 1.0), (7.0, 0.5), (9.0, 1.0)]]);
}

#[test]
fn one_lane_per_track_however_many_items_ride() {
    let project = song((0..3).map(|n| audio(n + 1, n as f64 * 3.0, 2.0)).collect(), |parts| {
        parts.envelopes = (1..=3).map(|id| ride(id, Target::ItemVolume(ItemId(id)), &[(0.0, 0.7)])).collect();
    });
    let lanes = lanes(&project);
    assert_eq!(lanes.len(), 1);
    assert_eq!(lanes[0].iter().filter(|(_, value)| *value == 0.7).count(), 3);
    assert!(lanes[0].windows(2).all(|pair| pair[0].0 <= pair[1].0));
}

/// Read again, the lane is each item's own ride.
#[test]
fn a_ride_comes_back_to_its_item() {
    let project = track_of_items(&[(1.0, 2.0, 0.2), (4.0, 2.0, 0.9)]);
    let back = through(&project).project;
    for (item, value) in [(1, 0.2), (2, 0.9)] {
        let envelope = back.automation.on(&Target::ItemVolume(ItemId(item)).address()).expect("its ride");
        let points: Vec<_> = envelope.points.iter().map(|point| (point.at, point.value)).collect();
        assert_eq!(points, [(0.0, value), (1.0, value)]);
    }
}

/// A ride that is still moving where its item ends goes on moving to there.
#[test]
fn a_ride_past_its_items_end_is_cut_there() {
    let project = song(vec![audio(1, 0.0, 2.0)], |parts| {
        parts.envelopes = vec![ride(1, Target::ItemVolume(ItemId(1)), &[(0.0, 0.0), (4.0, 1.0)])];
    });
    let lane = lanes(&project).remove(0);
    assert_eq!(lane.len(), 3);
    assert!((lane[1].0 - 2.0).abs() < 1e-5 && (lane[1].1 - 0.5).abs() < 1e-5, "{lane:?}");
    assert_eq!(lane[2], (2.0, 1.0));
}

/// A volume envelope the fader trims is written as what is heard, and read
/// as the control's own value.
#[test]
fn a_track_and_the_master_keep_their_volume_and_pan() {
    let project = song(vec![], |parts| {
        parts.tracks[0].strip = Strip {
            gain: 0.5,
            pan: 0.25,
            ..Strip::default()
        };
        parts.envelopes = vec![
            ride(1, Target::Volume(TrackId(1)), &[(0.0, 1.0), (2.0, 0.5)]),
            ride(2, Target::Pan(TrackId(1)), &[(0.0, -1.0), (2.0, 0.5)]),
            ride(3, Target::MasterVolume, &[(1.0, 0.75)]),
        ];
    });
    assert_eq!(
        lanes(&project),
        [vec![(0.0, 0.5), (2.0, 0.25)], vec![(0.0, 0.125), (2.0, 0.875)], vec![(1.0, 0.75)]]
    );
    let back = through(&project).project;
    let points = |target: Target| -> Vec<(f64, f64)> {
        let envelope = back.automation.on(&target.address()).expect("an envelope");
        envelope.points.iter().map(|point| (point.at, point.value)).collect()
    };
    assert_eq!(points(Target::Volume(TrackId(1))), [(0.0, 0.5), (2.0, 0.25)]);
    assert_eq!(points(Target::Pan(TrackId(1))), [(0.0, -0.75), (2.0, 0.75)]);
    assert_eq!(points(Target::MasterVolume), [(1.0, 0.75)]);
    assert_eq!(back.automation.mode_of(ModeOwner::Track(TrackId(1))), Mode::Read);
    assert_eq!(back.automation.mode_of(ModeOwner::Master), Mode::Read);
    // Written again it is the same: read, its fader trims nothing.
    assert_eq!(lanes(&back), lanes(&project));
}

/// Automation switched off isn't sent.
#[test]
fn an_envelope_that_does_not_play_is_listed() {
    let project = song(vec![], |parts| {
        parts.envelopes = vec![ride(1, Target::Volume(TrackId(1)), &[(0.0, 0.5)])];
        parts.automation_modes = vec![OwnedMode {
            owner: ModeOwner::Track(TrackId(1)),
            mode: Mode::Off,
        }];
    });
    assert_eq!(lanes(&project), Vec::<Vec<(f64, f64)>>::new());
    let said = written(&project).not_written;
    assert!(said.iter().any(|entry| entry.what == What::Envelopes { count: 1 }), "{said:?}");
}
