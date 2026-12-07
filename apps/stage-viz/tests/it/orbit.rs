//! The panel's camera arithmetic (old Studio's pane tests, unchanged).

use bevy::math::Vec3;
use stage_viz::CameraState;
use stage_viz::orbit::Orbit;

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-3
}

#[test]
fn an_orbit_reads_back_the_state_it_was_made_from() {
    let state = CameraState::new(Vec3::new(2.0, -8.0, 3.0), Vec3::new(0.0, 0.0, 1.0), 45.0);
    let back = Orbit::from_state(&state).state();
    assert!(close(back.eye, state.eye), "{:?} vs {:?}", back.eye, state.eye);
    assert!(close(back.look, state.look));
    assert!((back.fov_deg - 45.0).abs() < 1e-6);
}

#[test]
fn turning_keeps_the_distance_and_the_look_point() {
    let mut orbit = Orbit::from_state(&CameraState::new(Vec3::new(0.0, -10.0, 2.0), Vec3::new(0.0, 0.0, 1.0), 50.0));
    let before = orbit.distance;
    orbit.turn(120.0, -40.0);
    let state = orbit.state();
    assert!((state.eye.distance(state.look) - before).abs() < 1e-3);
    assert!(close(state.look, Vec3::new(0.0, 0.0, 1.0)));
    assert!(state.eye.x.abs() > 0.1, "it moved round");
}

#[test]
fn the_pitch_never_flips_over_the_top() {
    let mut orbit = Orbit::default();
    orbit.turn(0.0, 10_000.0);
    assert!(orbit.pitch <= 1.5);
    orbit.turn(0.0, -10_000.0);
    assert!(orbit.pitch >= -1.4);
}

#[test]
fn the_wheel_comes_closer_and_stops() {
    let mut orbit = Orbit::default();
    orbit.zoom(-100.0);
    assert!(orbit.distance < 10.0);
    for _ in 0..1000 {
        orbit.zoom(-500.0);
    }
    assert!(orbit.distance >= 0.5);
}

#[test]
fn a_pan_moves_the_look_point_not_the_angle() {
    let mut orbit = Orbit::default();
    let (yaw, pitch) = (orbit.yaw, orbit.pitch);
    orbit.pan(100.0, 0.0);
    assert!(orbit.look.x.abs() > 0.1);
    assert_eq!((orbit.yaw, orbit.pitch), (yaw, pitch));
}
