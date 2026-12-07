//! The free camera, on a fake clock: synthetic mouse, wheel, trackpad and
//! key state through the viewer's own systems (`window_camera_input`,
//! `apply_camera_input`, `camera_keys`, `drive_camera`), read back as the
//! main camera's transform.

use bevy::input::gestures::PinchGesture;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use stage_viz::camera::{ActiveCamera, CameraPreset, CameraState, Cameras, MainCamera, apply_command_line, camera_keys, drive_camera};
use stage_viz::controls::{CameraInputs, VenueDir, WindowPointer, apply_camera_input, window_camera_input};
use stage_viz::orbit::Orbit;

fn wide() -> CameraPreset {
    CameraPreset::new("Wide", [0.0, -10.0, 2.0], [0.0, 0.0, 1.0], 50.0)
}

fn drums() -> CameraPreset {
    CameraPreset::new("Drums", [3.0, -4.0, 2.5], [1.0, 2.0, 1.2], 35.0)
}

/// The viewer's camera systems over two presets on keys 1 and 2, the
/// view on Wide, the clock moved by hand 16 ms a frame.
fn viewer(venue: Option<std::path::PathBuf>) -> App {
    let mut cameras = Cameras::default();
    cameras.store(wide());
    cameras.store(drums());
    cameras.set_slot(1, "Wide");
    cameras.set_slot(2, "Drums");
    let mut active = ActiveCamera::new(cameras, Some("Wide"), wide().state(), 200.0);
    active.wide = Some("Wide".into());
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), TransformPlugin))
        .init_asset::<Mesh>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(std::time::Duration::from_millis(16)))
        .insert_resource(active)
        .insert_resource(ButtonInput::<MouseButton>::default())
        .insert_resource(ButtonInput::<KeyCode>::default())
        .insert_resource(AccumulatedMouseMotion::default())
        .insert_resource(AccumulatedMouseScroll::default())
        .add_message::<PinchGesture>()
        .init_resource::<CameraInputs>()
        .init_resource::<WindowPointer>()
        .insert_resource(VenueDir(venue))
        .add_systems(Update, (window_camera_input, apply_camera_input, camera_keys, drive_camera).chain());
    app.world_mut().spawn((MainCamera, Transform::default(), Projection::Perspective(PerspectiveProjection::default())));
    app.update();
    app
}

/// One frame with this input held, then let go.
fn frame(app: &mut App, input: impl FnOnce(&mut World)) {
    input(app.world_mut());
    app.update();
    let world = app.world_mut();
    world.resource_mut::<ButtonInput<MouseButton>>().clear();
    world.resource_mut::<ButtonInput<KeyCode>>().clear();
    *world.resource_mut::<AccumulatedMouseMotion>() = AccumulatedMouseMotion::default();
    *world.resource_mut::<AccumulatedMouseScroll>() = AccumulatedMouseScroll::default();
}

fn transform(app: &mut App) -> Transform {
    *app.world_mut().query_filtered::<&Transform, With<MainCamera>>().single(app.world()).unwrap()
}

fn close(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-4
}

fn drag(app: &mut App, button: MouseButton, by: Vec2) {
    frame(app, |world| {
        world.resource_mut::<ButtonInput<MouseButton>>().press(button);
        world.resource_mut::<AccumulatedMouseMotion>().delta = by;
    });
    app.world_mut().resource_mut::<ButtonInput<MouseButton>>().release(button);
}

#[test]
fn a_left_drag_orbits_round_the_presets_look_point_from_its_eye() {
    let mut app = viewer(None);
    assert!(close(transform(&mut app).translation, Vec3::new(0.0, -10.0, 2.0)), "on Wide");
    drag(&mut app, MouseButton::Left, Vec2::new(120.0, -30.0));
    let mut expected = Orbit::from_state(&wide().state());
    expected.turn(120.0, -30.0);
    let want = expected.state().transform();
    let got = transform(&mut app);
    assert!(close(got.translation, want.translation), "{:?} vs {:?}", got.translation, want.translation);
    assert!(got.rotation.angle_between(want.rotation) < 1e-4);
    let look = Vec3::new(0.0, 0.0, 1.0);
    assert!((got.translation.distance(look) - wide().state().eye.distance(look)).abs() < 1e-4, "the same distance from the look point");
    assert!(app.world().resource::<ActiveCamera>().held(), "held by the hand");
}

#[test]
fn a_right_or_middle_drag_and_two_fingers_pan_and_keep_the_angle() {
    for button in [MouseButton::Right, MouseButton::Middle] {
        let mut app = viewer(None);
        let before = transform(&mut app);
        drag(&mut app, button, Vec2::new(80.0, 0.0));
        let after = transform(&mut app);
        assert!(after.translation.distance(before.translation) > 0.5, "{button:?} moved it");
        assert!(after.rotation.angle_between(before.rotation) < 1e-4, "{button:?} kept the angle");
    }
    let mut app = viewer(None);
    let before = transform(&mut app);
    frame(&mut app, |world| *world.resource_mut::<AccumulatedMouseScroll>() = AccumulatedMouseScroll { unit: MouseScrollUnit::Pixel, delta: Vec2::new(-60.0, 0.0) });
    let after = transform(&mut app);
    assert!(after.translation.distance(before.translation) > 0.3, "a trackpad's two fingers pan");
    assert!(after.rotation.angle_between(before.rotation) < 1e-4);
}

#[test]
fn the_wheel_and_a_pinch_dolly_toward_the_focus_point() {
    let look = Vec3::new(0.0, 0.0, 1.0);
    let start = wide().state().eye.distance(look);
    let mut app = viewer(None);
    frame(&mut app, |world| *world.resource_mut::<AccumulatedMouseScroll>() = AccumulatedMouseScroll { unit: MouseScrollUnit::Line, delta: Vec2::new(0.0, 1.0) });
    let one_notch = transform(&mut app).translation.distance(look);
    assert!((one_notch - start * (1.0 - 40.0 * 0.002)).abs() < 1e-3, "a notch up comes 8 % closer: {start} -> {one_notch}");
    frame(&mut app, |world| *world.resource_mut::<AccumulatedMouseScroll>() = AccumulatedMouseScroll { unit: MouseScrollUnit::Line, delta: Vec2::new(0.0, -2.0) });
    assert!(transform(&mut app).translation.distance(look) > one_notch, "down goes back");
    let before = transform(&mut app).translation.distance(look);
    frame(&mut app, |world| {
        world.write_message(PinchGesture(0.1));
    });
    assert!(transform(&mut app).translation.distance(look) < before, "a pinch out comes closer");
}

#[test]
fn esc_and_a_preset_key_put_the_preset_back_exactly() {
    let mut app = viewer(None);
    drag(&mut app, MouseButton::Left, Vec2::new(200.0, 50.0));
    assert!(!close(transform(&mut app).translation, wide().state().eye));
    frame(&mut app, |world| world.resource_mut::<ButtonInput<KeyCode>>().press(KeyCode::Escape));
    assert_eq!(transform(&mut app), wide().state().transform(), "Esc: Wide, exactly");
    assert!(!app.world().resource::<ActiveCamera>().held());
    drag(&mut app, MouseButton::Left, Vec2::new(-90.0, 10.0));
    frame(&mut app, |world| world.resource_mut::<ButtonInput<KeyCode>>().press(KeyCode::Digit2));
    assert_eq!(transform(&mut app), drums().state().transform(), "key 2: Drums, exactly");
}

#[test]
fn a_shows_cut_leaves_a_held_view_unless_follow_cuts_is_on() {
    let mut app = viewer(None);
    drag(&mut app, MouseButton::Left, Vec2::new(150.0, 0.0));
    let held = transform(&mut app);
    {
        let world = app.world_mut();
        let now = world.resource::<Time>().elapsed_secs();
        assert!(apply_command_line(&mut world.resource_mut::<ActiveCamera>(), "camera 2", now, 120.0));
    }
    frame(&mut app, |_| {});
    assert_eq!(transform(&mut app), held, "the hand holds it");
    frame(&mut app, |world| world.resource_mut::<ButtonInput<KeyCode>>().press(KeyCode::KeyF));
    assert!(app.world().resource::<ActiveCamera>().follow_cuts, "F turns follow cuts on");
    {
        let world = app.world_mut();
        let now = world.resource::<Time>().elapsed_secs();
        apply_command_line(&mut world.resource_mut::<ActiveCamera>(), "camera 2", now, 120.0);
    }
    frame(&mut app, |_| {});
    assert_eq!(transform(&mut app), drums().state().transform(), "following the cuts, the cut moves it");
}

#[test]
fn cmd_s_saves_the_view_as_a_venue_preset_in_cameras_json() {
    let folder = std::env::temp_dir().join(format!("stage-viz-save-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut app = viewer(Some(folder.clone()));
    drag(&mut app, MouseButton::Left, Vec2::new(60.0, 20.0));
    let at = transform(&mut app);
    frame(&mut app, |world| {
        let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyCode::SuperLeft);
        keys.press(KeyCode::KeyS);
    });
    let saved = Cameras::load(&folder).unwrap().expect("cameras.json written");
    let preset = saved.preset("View 1").expect("View 1");
    let state = CameraState::new(Vec3::from_array(preset.eye), Vec3::from_array(preset.look), preset.fov_deg);
    assert!(close(state.transform().translation, at.translation), "where the view was");
    assert_eq!(saved.slot(3, None), Some("View 1"), "on the first free key");
    let _ = std::fs::remove_dir_all(&folder);
}
