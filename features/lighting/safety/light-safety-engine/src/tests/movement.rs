//! Where a head may point: its limits, its speed, and the zones it's kept
//! out of while it's lit.
//!
//! The room: a head hung 5 m up at the middle, straight down at rest, and an
//! audience from 3 to 12 m in front of it, their heads at 2.2 m. In front of
//! it is `-y`: panned to 180, it tilts over them. The near edge of the box is
//! then its foot, at atan(3 / 5) of tilt, and the far edge its top, at
//! atan(12 / 2.8).

use fixture::{Attribute, ChanId};
use light_safety::{KeepOut, MovementLimit, Protected, SafetyAction, SafetyRules, Turn};
use patch::{Placement, Quat, Selection, Vec3};
use proptest::prelude::*;

use crate::movement::{self, Darkens, Head};
use crate::tests::values;
use crate::{SafetyReading, SafetyState, clamp};

const FRAME: f32 = 1.0 / 40.0;
const NEAR_EDGE: f32 = 30.964;
const FAR_EDGE: f32 = 76.866;
/// How far outside a zone a head stops, and how closely its edge is found.
const STOPS: f32 = 1.0;
const FOUND: f32 = 0.01;

fn at(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3 { x, y, z }
}

const UPRIGHT: Quat = Quat {
    w: 1.0,
    x: 0.0,
    y: 0.0,
    z: 0.0,
};

fn hung() -> Head {
    Head {
        placement: Some(Placement {
            position: at(0.0, 0.0, 5.0),
            orientation: UPRIGHT,
        }),
        ..Head::default()
    }
}

fn audience() -> KeepOut {
    KeepOut {
        name: "Audience".into(),
        from: at(6.0, -3.0, 0.0),
        to: at(-6.0, -12.0, 2.2),
        margin_deg: 0.0,
    }
}

fn free(chan: ChanId) -> MovementLimit {
    MovementLimit {
        target: Selection::Chans(vec![chan]),
        pan: None,
        tilt: None,
        max_deg_per_second: None,
        keep_out: Vec::new(),
    }
}

/// Head 1 out of the audience, at 200 degrees a second: 5 a frame.
fn kept_out() -> MovementLimit {
    MovementLimit {
        max_deg_per_second: Some(200.0),
        keep_out: vec![audience()],
        ..free(1)
    }
}

fn limited(limits: &[MovementLimit]) -> SafetyRules {
    SafetyRules::default()
        .apply(&SafetyAction::SetMovement { movement: limits.to_vec() })
        .unwrap()
}

fn chans(selection: &Selection) -> Vec<ChanId> {
    match selection {
        Selection::Chans(chans) => chans.clone(),
        _ => Vec::new(),
    }
}

fn state(rules: &SafetyRules, head: Head) -> SafetyState {
    let mut state = SafetyState::for_rules(rules, [1, 2], chans).with_movement(rules, [(1, head)], chans);
    // Known to be wherever it's first asked for.
    state.movers.iter_mut().for_each(|mover| mover.known = true);
    state
}

/// A frame of head 1 at full, asked for (`pan`, `tilt`): its pan, tilt and
/// level, and the reading.
fn frame(rules: &SafetyRules, state: &mut SafetyState, (pan, tilt): (f32, f32)) -> ((f32, f32), f32, SafetyReading) {
    let mut map = values(&[(1, 1.0)], &[]);
    map.insert((1, Attribute::Pan), pan);
    map.insert((1, Attribute::Tilt), tilt);
    let reading = clamp(&mut map, rules, state, FRAME);
    (
        (map[&(1, Attribute::Pan)], map[&(1, Attribute::Tilt)]),
        map[&(1, Attribute::Dimmer)],
        reading,
    )
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= FOUND
}

#[test]
fn a_head_asked_into_a_keep_out_zone_stops_at_its_edge() {
    let rules = limited(&[kept_out()]);
    for (tilt, edge) in [
        (35.0, NEAR_EDGE - STOPS),
        (50.0, NEAR_EDGE - STOPS),
        (60.0, FAR_EDGE + STOPS),
        (76.0, FAR_EDGE + STOPS),
    ] {
        let (aim, level, reading) = frame(&rules, &mut state(&rules, hung()), (180.0, tilt));
        assert!(near(aim.0, 180.0) && near(aim.1, edge), "asked for {tilt}: {aim:?}, not {edge}");
        assert_eq!((level, reading.stopped, reading.darkened), (1.0, 1, 0), "lit, at the edge");
    }
    // Beside them it's sent where it's asked.
    for tilt in [0.0, 29.0, 78.0, -60.0] {
        let (aim, level, reading) = frame(&rules, &mut state(&rules, hung()), (180.0, tilt));
        assert_eq!((aim, level, reading), ((180.0, tilt), 1.0, SafetyReading::default()));
    }
}

#[test]
fn a_margin_and_a_coarse_channel_keep_the_beams_edge_out_too() {
    let mut limit = kept_out();
    limit.keep_out[0].margin_deg = 8.0;
    let rules = limited(&[limit]);
    let head = Head {
        rounding_deg: 1.5,
        ..hung()
    };
    let (aim, ..) = frame(&rules, &mut state(&rules, head), (180.0, 40.0));
    assert!(near(aim.1, NEAR_EDGE - 8.0 - 1.5 - STOPS), "{aim:?}");
}

#[test]
fn a_head_on_its_way_past_a_zone_is_dark_in_it() {
    let rules = limited(&[kept_out()]);
    let mut state = state(&rules, hung());
    assert_eq!(frame(&rules, &mut state, (180.0, 0.0)).0, (180.0, 0.0));
    let mut lit_at = Vec::new();
    let mut dark_at = Vec::new();
    for n in 1..=20 {
        let ((_, tilt), level, _) = frame(&rules, &mut state, (180.0, 100.0));
        assert!((tilt - 5.0 * n as f32).abs() < 1e-3, "five degrees a frame: {tilt}");
        assert_eq!(state.moving(), n < 20);
        if level > 0.0 {
            lit_at.push(tilt.round())
        } else {
            dark_at.push(tilt.round())
        }
    }
    // Dark from the frame whose way enters it to the one whose way leaves it.
    assert_eq!(dark_at, (7..=16).map(|n| 5.0 * n as f32).collect::<Vec<_>>());
    assert_eq!(lit_at, [5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 85.0, 90.0, 95.0, 100.0]);
}

/// A frame's step can be wider than what it passes: a beam's width of zone.
#[test]
fn a_step_over_a_thin_zone_is_seen() {
    let mut limit = kept_out();
    limit.max_deg_per_second = Some(1600.0);
    limit.keep_out[0] = KeepOut {
        name: "Rail".into(),
        from: at(-1.0, -5.0, 0.0),
        to: at(1.0, -5.2, 0.1),
        margin_deg: 1.0,
    };
    let rules = limited(&[limit]);
    let mut state = state(&rules, hung());
    let levels: Vec<f32> = [0.0, 80.0, 80.0, 80.0]
        .map(|tilt| frame(&rules, &mut state, (180.0, tilt)).1)
        .to_vec();
    assert_eq!(levels, [1.0, 1.0, 0.0, 1.0], "40 degrees a frame, over it on the second");
}

#[test]
fn a_zone_set_where_a_head_points_darkens_it_till_it_is_out() {
    let before = SafetyRules::default();
    let mut was = state(&before, hung());
    assert_eq!(frame(&before, &mut was, (180.0, 45.0)).1, 1.0);
    let rules = limited(&[kept_out()]);
    let mut now = state(&rules, hung());
    now.carry_from(&was, Some);
    let levels: Vec<f32> = (0..6).map(|_| frame(&rules, &mut now, (180.0, 45.0)).1).collect();
    assert_eq!(levels, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], "15 degrees to the edge, five a frame");
}

#[test]
fn a_head_with_no_place_in_the_patch_or_nowhere_to_point_is_dark() {
    let rules = limited(&[kept_out()]);
    let (_, level, reading) = frame(&rules, &mut state(&rules, Head::default()), (0.0, 0.0));
    assert_eq!((level, reading.darkened), (0.0, 1), "it can't be told where it points");
    // Without a zone it needs no place.
    let slow = limited(&[MovementLimit {
        max_deg_per_second: Some(200.0),
        ..free(1)
    }]);
    assert_eq!(frame(&slow, &mut state(&slow, Head::default()), (0.0, 0.0)).1, 1.0);
    // Held to where every aim is in the zone, or to two turns with nothing in common.
    let turn = |from_deg, to_deg| Some(Turn { from_deg, to_deg });
    let inside = limited(&[MovementLimit {
        pan: turn(180.0, 180.0),
        tilt: turn(40.0, 60.0),
        ..kept_out()
    }]);
    assert_eq!(frame(&inside, &mut state(&inside, hung()), (180.0, 50.0)).1, 0.0);
    let apart = limited(&[
        MovementLimit {
            tilt: turn(0.0, 10.0),
            ..free(1)
        },
        MovementLimit {
            tilt: turn(20.0, 30.0),
            ..free(1)
        },
    ]);
    assert_eq!(frame(&apart, &mut state(&apart, hung()), (0.0, 5.0)).1, 0.0);
}

#[test]
fn a_head_is_held_to_every_limit_that_names_it() {
    let turn = |from_deg, to_deg| Some(Turn { from_deg, to_deg });
    let rules = limited(&[
        MovementLimit {
            pan: turn(-90.0, 45.0),
            max_deg_per_second: Some(400.0),
            ..free(1)
        },
        MovementLimit {
            pan: turn(-30.0, 90.0),
            tilt: turn(-20.0, 60.0),
            max_deg_per_second: Some(200.0),
            ..free(1)
        },
        MovementLimit {
            pan: turn(0.0, 0.0),
            ..free(2)
        },
    ]);
    let mut state = state(&rules, hung());
    assert_eq!(state.limited().collect::<Vec<_>>(), [1], "2 isn't a head");
    let (aim, _, reading) = frame(&rules, &mut state, (45.0, 60.0));
    assert_eq!((aim, reading.stopped), ((45.0, 60.0), 0));
    assert_eq!(frame(&rules, &mut state, (-200.0, 60.0)).0, (40.0, 60.0), "the slower of the two");
    for _ in 0..40 {
        frame(&rules, &mut state, (-200.0, -90.0));
    }
    assert_eq!(frame(&rules, &mut state, (-200.0, -90.0)).0, (-30.0, -20.0));
}

#[test]
fn a_head_with_no_limits_is_left_alone() {
    let rules = SafetyRules::default();
    let mut state = state(&rules, hung());
    for aim in [(180.0, 45.0), (100.0, 200.0), (270.0, -135.0)] {
        assert_eq!(frame(&rules, &mut state, aim), (aim, 1.0, SafetyReading::default()));
    }
    assert!(!state.moving());
}

/// An aim faded across the back of a head goes on the way it was turning, as
/// far as the head turns; it doesn't come all the way round.
#[test]
fn a_head_crossing_behind_itself_goes_the_short_way() {
    let rules = SafetyRules::default();
    let mut state = state(&rules, hung());
    let mut sent = Vec::new();
    for turned in 0..=20u8 {
        let straight = -170.0 - f32::from(turned) * 5.0;
        let solved = if straight < -180.0 { straight + 360.0 } else { straight };
        let ((pan, tilt), ..) = frame(&rules, &mut state, (solved, 70.0));
        assert!(
            near((pan - solved).rem_euclid(360.0).min((solved - pan).rem_euclid(360.0)), 0.0),
            "the same aim"
        );
        assert!(near(tilt, 70.0));
        sent.push(pan);
    }
    assert!(sent.windows(2).all(|two| (two[1] - two[0]).abs() < 6.0), "{sent:?}");
    // Past its end there's only the long way.
    let ((pan, _), ..) = frame(&rules, &mut state, (80.0, 70.0));
    assert!(near(pan, 80.0), "{pan}");
}

#[test]
fn a_dark_head_stays_dark_under_a_protected_level_and_with_no_dimmer() {
    let protected = Protected {
        target: Selection::Chans(vec![1]),
        max_level: 1.0,
        min_level: 0.4,
        survives_blackout: true,
    };
    let rules = limited(&[kept_out()])
        .apply(&SafetyAction::SetProtected {
            protected: vec![protected],
        })
        .unwrap();
    assert_eq!(frame(&rules, &mut state(&rules, Head::default()), (0.0, 0.0)).1, 0.0);
    let rules = limited(&[kept_out()]);
    let mut map = values(&[], &[]);
    map.insert((1, Attribute::Tilt), 0.0);
    clamp(&mut map, &rules, &mut state(&rules, Head::default()), FRAME);
    assert_eq!(map.get(&(1, Attribute::Dimmer)), Some(&0.0));
}

/// What kept it dark was the limits: gone, it's lit, whatever it was before.
#[test]
fn a_head_kept_dark_is_lit_again_once_its_limits_are_gone() {
    let rules = limited(&[kept_out()]);
    let mut was = state(&rules, Head::default());
    assert_eq!(frame(&rules, &mut was, (180.0, 45.0)).1, 0.0);
    let cleared = SafetyRules::default();
    let mut now = state(&cleared, Head::default());
    now.carry_from(&was, Some);
    assert_eq!(
        frame(&cleared, &mut now, (180.0, 45.0)),
        ((180.0, 45.0), 1.0, SafetyReading::default())
    );
}

/// A place nobody can reckon with isn't a head out of everyone's way.
#[test]
fn a_head_hung_at_no_real_place_is_dark() {
    let rules = limited(&[kept_out()]);
    let none = Quat { w: 0.0, ..UPRIGHT };
    for (position, orientation) in [
        (at(f64::NAN, 0.0, 5.0), UPRIGHT),
        (at(0.0, f64::INFINITY, 5.0), UPRIGHT),
        (at(0.0, 0.0, 1e300), UPRIGHT),
        (at(0.0, 0.0, 5.0), Quat { x: f64::NAN, ..UPRIGHT }),
        (at(0.0, 0.0, 5.0), none),
    ] {
        let placement = Some(Placement { position, orientation });
        let head = Head {
            placement,
            ..Head::default()
        };
        let (_, level, reading) = frame(&rules, &mut state(&rules, head), (0.0, 0.0));
        assert_eq!((level, reading.darkened), (0.0, 1), "{position:?} {orientation:?}");
    }
    // An aim that isn't a number leaves nothing behind for a limit set after.
    let before = SafetyRules::default();
    let mut was = state(&before, hung());
    frame(&before, &mut was, (f32::NAN, f32::INFINITY));
    let mut now = state(&rules, hung());
    now.carry_from(&was, Some);
    let last = (0..60).map(|_| frame(&rules, &mut now, (0.0, 0.0))).last().unwrap();
    assert_eq!((last.0, last.1), ((0.0, 0.0), 1.0));
}

/// While the wire holds a stop's frame a head stays where that frame has it,
/// though later frames were worked out, and goes on from there.
#[test]
fn a_held_head_goes_on_from_the_frame_on_the_wire() {
    let slow = limited(&[MovementLimit {
        max_deg_per_second: Some(200.0),
        ..free(1)
    }]);
    let mut now = state(&slow, hung());
    frame(&slow, &mut now, (0.0, 0.0));
    for _ in 0..6 {
        frame(&slow, &mut now, (0.0, 100.0));
    }
    now.hold(Some(2)); // Worked out to 30 degrees; the wire has 20.
    now.hold(Some(0)); // Held already.
    for _ in 0..40 {
        assert_eq!(frame(&slow, &mut now, (0.0, 0.0)).0, (0.0, 20.0));
    }
    assert!(!now.moving());
    // An edit meanwhile: still held.
    let mut edited = state(&slow, hung());
    edited.carry_from(&now, Some);
    assert_eq!(frame(&slow, &mut edited, (0.0, 0.0)).0, (0.0, 20.0));
    edited.release();
    assert_eq!(frame(&slow, &mut edited, (0.0, 0.0)).0, (0.0, 15.0), "five degrees a frame");
    // No limits: it's sent what the show asks, held or not.
    let open = SafetyRules::default();
    let mut any = state(&open, hung());
    any.hold(Some(0));
    assert_eq!(frame(&open, &mut any, (10.0, 90.0)).0, (10.0, 90.0));
}

/// A head with a shutter and no dimmer (a discharge lamp): dark by its
/// shutter where that's known to close it.
#[test]
fn a_head_with_no_level_is_darkened_by_its_shutter() {
    let rules = limited(&[kept_out()]);
    let sent = |state: &mut SafetyState, tilt: f32| {
        let mut map = values(&[], &[(1, 1.0)]);
        map.insert((1, Attribute::Pan), 180.0);
        map.insert((1, Attribute::Tilt), tilt);
        let reading = clamp(&mut map, &rules, state, FRAME);
        (map[&(1, Attribute::Tilt)], map[&(1, Attribute::Strobe)], reading)
    };
    let head = |darkens| Head { darkens, ..hung() };
    let mut shut = state(&rules, head(Darkens::ByShutter));
    assert_eq!(sent(&mut shut, 0.0).1, 1.0);
    let way: Vec<f32> = (0..20).map(|_| sent(&mut shut, 100.0).1).collect();
    assert_eq!(
        way.iter().filter(|shutter| **shutter == 0.0).count(),
        10,
        "closed over the zone: {way:?}"
    );
    // Nothing darkens it: it stays on its own side of the zone, lit.
    let mut open = state(&rules, head(Darkens::Not));
    sent(&mut open, 0.0);
    for _ in 0..60 {
        let (tilt, shutter, reading) = sent(&mut open, 100.0);
        assert!(tilt < NEAR_EDGE && shutter == 1.0 && reading.lit == 0, "{tilt}");
    }
    assert_eq!(sent(&mut open, 100.0).2.stopped, 1);
    assert!(!open.moving());
    // It can go back, and one nobody can keep out is counted.
    let back = (0..20).map(|_| sent(&mut open, 0.0).0).last();
    assert_eq!(back, Some(0.0));
    let mut lost = state(
        &rules,
        Head {
            darkens: Darkens::Not,
            ..Head::default()
        },
    );
    let reading = sent(&mut lost, 0.0).2;
    assert_eq!((reading.lit, reading.darkened), (1, 0));
}

/// The nearest a ray from `at` along `beam` passes each point of the box's
/// faces, a grid of them: the narrowest angle, degrees. Told another way than
/// the stage does.
fn apart(at: Vec3, beam: Vec3, zone: &KeepOut) -> f64 {
    const GRID: u32 = 12;
    let mut least = f64::INFINITY;
    let place = |a: f64, b: f64, n: u32| a + (b - a) * f64::from(n) / f64::from(GRID);
    for i in 0..=GRID {
        for j in 0..=GRID {
            for k in 0..=GRID {
                if [i, j, k].iter().all(|n| *n != 0 && *n != GRID) {
                    continue;
                }
                let p = Vec3 {
                    x: place(zone.from.x, zone.to.x, i) - at.x,
                    y: place(zone.from.y, zone.to.y, j) - at.y,
                    z: place(zone.from.z, zone.to.z, k) - at.z,
                };
                let far = (p.x * p.x + p.y * p.y + p.z * p.z).sqrt();
                let along = (p.x * beam.x + p.y * beam.y + p.z * beam.z) / far;
                least = least.min(along.clamp(-1.0, 1.0).acos().to_degrees());
            }
        }
    }
    least
}

/// Whether the ray enters the box (the slabs' test).
fn enters(at: Vec3, beam: Vec3, zone: &KeepOut) -> bool {
    let (mut first, mut last) = (0.0_f64, f64::INFINITY);
    for (at, along, a, b) in [
        (at.x, beam.x, zone.from.x, zone.to.x),
        (at.y, beam.y, zone.from.y, zone.to.y),
        (at.z, beam.z, zone.from.z, zone.to.z),
    ] {
        let (min, max) = (a.min(b), a.max(b));
        if along.abs() < 1e-12 {
            if at < min || at > max {
                return false;
            }
            continue;
        }
        let (a, b) = ((min - at) / along, (max - at) / along);
        first = first.max(a.min(b));
        last = last.min(a.max(b));
    }
    first <= last
}

fn point(reach: f64) -> impl Strategy<Value = Vec3> {
    (-reach..reach, -reach..reach, 0.0..reach).prop_map(|(x, y, z)| at(x, y, z))
}

fn mount() -> impl Strategy<Value = Quat> {
    (-1.0f64..1.0, -1.0f64..1.0, -1.0f64..1.0, 0.05f64..1.0).prop_map(|(x, y, z, w)| {
        let long = (w * w + x * x + y * y + z * z).sqrt();
        Quat {
            w: w / long,
            x: x / long,
            y: y / long,
            z: z / long,
        }
    })
}

proptest! {
    /// Whatever a show asks for, frame after frame: no lit head's beam is in
    /// a zone, or nearer than its margin, or past its limits, and no head
    /// turns faster than its speed.
    #[test]
    fn no_lit_head_ever_breaks_its_limits(
        mount in mount(),
        from in point(8.0),
        zones in prop::collection::vec((point(10.0), point(10.0), 0.0f32..20.0), 1..3),
        tilt in (-135.0f32..0.0, 0.0f32..135.0),
        speed in 20.0f32..900.0,
        asked in prop::collection::vec((-400.0f32..400.0, -200.0f32..200.0, 1usize..12), 1..12),
    ) {
        let limit = MovementLimit {
            tilt: Some(Turn { from_deg: tilt.0, to_deg: tilt.1 }),
            max_deg_per_second: Some(speed),
            keep_out: zones.into_iter().map(|(from, to, margin_deg)| KeepOut { name: "Zone".into(), from, to, margin_deg }).collect(),
            ..free(1)
        };
        let rules = limited(std::slice::from_ref(&limit));
        let mut state = state(&rules, Head { placement: Some(Placement { position: from, orientation: mount }), ..Head::default() });
        let mut last: Option<(f32, f32)> = None;
        for (pan, tilt, frames) in asked {
            for _ in 0..frames {
                let (aim, level, _) = frame(&rules, &mut state, (pan, tilt));
                if let Some(last) = last {
                    let turned = (aim.0 - last.0).abs().max((aim.1 - last.1).abs());
                    prop_assert!(turned <= speed * FRAME + 1e-3, "turned {turned} in a frame at {speed} a second");
                }
                last = Some(aim);
                if level == 0.0 {
                    continue;
                }
                let turn = limit.tilt.unwrap();
                prop_assert!((turn.from_deg..=turn.to_deg).contains(&aim.1) && aim.0.abs() <= 270.0, "{aim:?}");
                let beam = movement::beam(mount, aim);
                for zone in &limit.keep_out {
                    prop_assert!(!enters(from, beam, zone), "{aim:?} lights {zone:?}");
                    let apart = apart(from, beam, zone);
                    prop_assert!(apart >= f64::from(zone.margin_deg) - 1e-3, "{aim:?} is {apart} degrees from {zone:?}");
                }
            }
        }
    }
}

/// The engine just started: the head may be pointing anywhere.
#[test]
fn a_head_nobody_knows_the_aim_of_is_dark_until_it_must_have_come() {
    let rules = limited(&[kept_out()]);
    let mut now = SafetyState::for_rules(&rules, [1], chans).with_movement(&rules, [(1, hung())], chans);
    // 270 degrees at 200 a second: 1.35 s.
    let dark = (0..200).take_while(|_| frame(&rules, &mut now, (0.0, 0.0)).1 == 0.0).count();
    assert!((54..=55).contains(&dark), "{dark} frames of 40 a second");
    assert!(!now.moving());
}

/// Dropped frames don't turn a head: it's no further on than its speed.
#[test]
fn a_head_turns_no_faster_for_frames_taken_back() {
    let rules = limited(&[MovementLimit {
        max_deg_per_second: Some(200.0),
        ..free(1)
    }]);
    let mut now = SafetyState::for_rules(&rules, [1], chans)
        .with_movement(&rules, [(1, hung())], chans)
        .taking_back();
    let mut sent = |k: u64, aim| {
        let shows = k * 1_200;
        now.showing(shows, 48_000, FRAME);
        let sent = frame(&rules, &mut now, aim).0;
        now.showed(shows);
        sent
    };
    sent(0, (0.0, 0.0));
    for k in 1..20 {
        let there = sent(k, (0.0, 120.0)).1;
        assert!(near(there, 5.0 * k as f32), "{there} at frame {k}");
        sent(k + 1, (0.0, 120.0));
        sent(k + 2, (0.0, 120.0));
    }
}
