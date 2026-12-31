//! Every rule with plain values: what a source gives where, what a route
//! adds, and what is refused.

use alloc::string::ToString;
use alloc::vec;

use super::*;

fn wave(id: u32, parameter: &str) -> Route {
    Route {
        id,
        source: Source::Wave {
            wave: Wave::Sine,
            rate: Rate::Hertz(2.0),
            phase: 0.0,
        },
        parameter: parameter.to_string(),
        depth: 0.25,
        bipolar: true,
        enabled: true,
    }
}

fn at(seconds: f64, quarters: f64) -> Place {
    Place { seconds, quarters }
}

#[test]
fn a_wave_comes_round_by_the_second_or_by_the_beat() {
    let saw = |rate| Source::Wave {
        wave: Wave::SawUp,
        rate,
        phase: 0.25,
    };
    assert_eq!(
        saw(Rate::Hertz(2.0)).at(at(0.25, 9.0)),
        Some(0.75),
        "half a cycle on from a quarter in"
    );
    assert_eq!(saw(Rate::Quarters(4.0)).at(at(9.0, 2.0)), Some(0.75), "two beats of four");
}

#[test]
fn a_drawn_pattern_repeats_each_cycle() {
    let drawn = Source::Pattern {
        points: vec![Point::new(0.0, 0.0), Point::new(0.5, 1.0), Point::new(1.0, 0.0)],
        rate: Rate::Quarters(1.0),
    };
    for beat in [0.0, 3.0, -2.0] {
        assert_eq!(drawn.at(at(0.0, beat + 0.25)), Some(0.5), "beat {beat}");
        assert_eq!(drawn.at(at(0.0, beat + 0.5)), Some(1.0), "beat {beat}");
    }
}

#[test]
fn a_follower_has_no_value_without_its_sound() {
    let follower = Source::Follower {
        of: Listen::Key,
        attack: 0.0,
        release: 0.1,
    };
    assert_eq!(follower.at(at(1.0, 2.0)), None);
    assert!(follower.listens_to_the_key());
}

#[test]
fn a_route_swings_both_ways_or_away_from_the_base() {
    let both = wave(1, "cutoff");
    let away = Route {
        bipolar: false,
        ..both.clone()
    };
    assert_eq!([0.0, 0.5, 1.0].map(|source| both.offset(source, 0.5)), [-0.5, 0.0, 0.5]);
    assert_eq!([0.0, 0.5, 1.0].map(|source| away.offset(source, -0.5)), [0.0, -0.25, -0.5]);
    assert_eq!(heard(0.9, 0.5), 1.0, "never outside the parameter's range");
    assert_eq!(heard(0.1, -0.5), 0.0);
}

#[test]
fn a_depth_is_a_parameter_with_an_address() {
    assert_eq!(depth_of(&depth_key(12)), Some(12));
    assert_eq!(depth_of("cutoff"), None);
    assert_eq!([0.0, 0.5, 1.0].map(depth_from), [-1.0, 0.0, 1.0]);
    assert_eq!(depth_to(depth_from(0.3)), 0.3);
}

#[test]
fn a_route_that_would_cycle_is_refused() {
    let mut routes = vec![];
    set(&mut routes, wave(1, "cutoff")).unwrap();
    set(&mut routes, wave(2, &depth_key(1))).unwrap();
    set(&mut routes, wave(3, &depth_key(2))).unwrap();
    let before = routes.clone();
    assert_eq!(
        set(&mut routes, wave(1, &depth_key(1))),
        Err(RouteError::WouldCycle { id: 1 }),
        "itself"
    );
    assert_eq!(
        set(&mut routes, wave(1, &depth_key(3))),
        Err(RouteError::WouldCycle { id: 1 }),
        "round three"
    );
    assert_eq!(routes, before, "refused, nothing changed");
}

#[test]
fn a_route_is_changed_in_place_and_takes_what_moved_it_along() {
    let mut routes = vec![];
    for route in [wave(1, "cutoff"), wave(2, &depth_key(1)), wave(3, &depth_key(2)), wave(4, "drive")] {
        set(&mut routes, route).unwrap();
    }
    set(&mut routes, wave(1, "resonance")).unwrap();
    assert_eq!(routes[0].parameter, "resonance");
    remove(&mut routes, 1).unwrap();
    assert_eq!(routes, [wave(4, "drive")]);
    assert_eq!(remove(&mut routes, 1), Err(RouteError::NoSuchRoute { id: 1 }));
}

#[test]
fn what_makes_no_sense_is_refused() {
    let refused = |route: Route| check(&[], &route).unwrap_err();
    let of = |source| Route {
        source,
        ..wave(1, "cutoff")
    };
    assert_eq!(refused(wave(1, "")), RouteError::NoParameter);
    assert_eq!(refused(wave(1, &depth_key(9))), RouteError::NoSuchRoute { id: 9 });
    assert_eq!(
        refused(Route {
            depth: 1.5,
            ..wave(1, "cutoff")
        }),
        RouteError::BadDepth { depth: 1.5 }
    );
    assert!(
        check(
            &[],
            &Route {
                depth: f64::NAN,
                ..wave(1, "cutoff")
            }
        )
        .is_err()
    );
    let wave_of = |wave, rate, phase| of(Source::Wave { wave, rate, phase });
    assert_eq!(
        refused(wave_of(Wave::Sine, Rate::Hertz(0.0), 0.0)),
        RouteError::BadRate { rate: 0.0 }
    );
    assert_eq!(
        refused(wave_of(Wave::Sine, Rate::Quarters(1.0), 2.0)),
        RouteError::BadValue { value: 2.0 }
    );
    assert_eq!(
        refused(wave_of(Wave::Steps { values: vec![0.5, 3.0] }, Rate::Hertz(1.0), 0.0)),
        RouteError::BadValue { value: 3.0 }
    );
    let pattern = |points| {
        of(Source::Pattern {
            points,
            rate: Rate::Hertz(1.0),
        })
    };
    assert_eq!(refused(pattern(vec![])), RouteError::BadPattern);
    assert_eq!(
        refused(pattern(vec![Point::new(0.5, 0.0), Point::new(0.0, 0.0)])),
        RouteError::BadPattern
    );
    assert_eq!(
        refused(of(Source::Follower {
            of: Listen::Input,
            attack: -1.0,
            release: 0.0
        })),
        RouteError::BadTime { seconds: -1.0 }
    );
    let full: Vec<Route> = (0..MOST as u32).map(|id| wave(id, "cutoff")).collect();
    assert_eq!(check(&full, &wave(99, "cutoff")), Err(RouteError::MatrixFull { most: MOST }));
    check(&full, &wave(3, "drive")).expect("one changed isn't one more");
}

#[test]
fn routes_are_put_on_again_in_an_order_that_works() {
    let routes = [wave(3, &depth_key(2)), wave(2, &depth_key(1)), wave(4, "drive"), wave(1, "cutoff")];
    let mut again = vec![];
    for route in in_order(&routes) {
        set(&mut again, route.clone()).unwrap();
    }
    assert_eq!(again.iter().map(|route| route.id).collect::<Vec<_>>(), [4, 1, 2, 3]);
}
