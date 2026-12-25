//! The free camera, on a fake clock: synthetic mouse, wheel, trackpad and
//! key state through the viewer's own systems (`window_camera_input`,
//! `apply_camera_input`, `camera_keys`, `drive_camera`), read back as the
//! main camera's transform.

use crate::camera::{ActiveCamera, CameraPreset, CameraState, Cameras, MainCamera, apply_command_line, camera_keys, drive_camera};
use crate::controls::{CameraInputs, VenueDir, WindowPointer, apply_camera_input, window_camera_input};
use crate::orbit::Orbit;
use bevy::input::gestures::PinchGesture;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;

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
    app.world_mut().spawn((
        MainCamera,
        Transform::default(),
        Projection::Perspective(PerspectiveProjection::default()),
    ));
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
    *app.world_mut()
        .query_filtered::<&Transform, With<MainCamera>>()
        .single(app.world())
        .unwrap()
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
    assert!(
        close(got.translation, want.translation),
        "{:?} vs {:?}",
        got.translation,
        want.translation
    );
    assert!(got.rotation.angle_between(want.rotation) < 1e-4);
    let look = Vec3::new(0.0, 0.0, 1.0);
    assert!(
        (got.translation.distance(look) - wide().state().eye.distance(look)).abs() < 1e-4,
        "the same distance from the look point"
    );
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
    frame(&mut app, |world| {
        *world.resource_mut::<AccumulatedMouseScroll>() = AccumulatedMouseScroll {
            unit: MouseScrollUnit::Pixel,
            delta: Vec2::new(-60.0, 0.0),
        }
    });
    let after = transform(&mut app);
    assert!(after.translation.distance(before.translation) > 0.3, "a trackpad's two fingers pan");
    assert!(after.rotation.angle_between(before.rotation) < 1e-4);
}

#[test]
fn the_wheel_and_a_pinch_dolly_toward_the_focus_point() {
    let look = Vec3::new(0.0, 0.0, 1.0);
    let start = wide().state().eye.distance(look);
    let mut app = viewer(None);
    frame(&mut app, |world| {
        *world.resource_mut::<AccumulatedMouseScroll>() = AccumulatedMouseScroll {
            unit: MouseScrollUnit::Line,
            delta: Vec2::new(0.0, 1.0),
        }
    });
    let one_notch = transform(&mut app).translation.distance(look);
    assert!(
        (one_notch - start * (1.0 - 40.0 * 0.002)).abs() < 1e-3,
        "a notch up comes 8 % closer: {start} -> {one_notch}"
    );
    frame(&mut app, |world| {
        *world.resource_mut::<AccumulatedMouseScroll>() = AccumulatedMouseScroll {
            unit: MouseScrollUnit::Line,
            delta: Vec2::new(0.0, -2.0),
        }
    });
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
    frame(&mut app, |world| {
        world.resource_mut::<ButtonInput<KeyCode>>().press(KeyCode::Escape)
    });
    assert_eq!(transform(&mut app), wide().state().transform(), "Esc: Wide, exactly");
    assert!(!app.world().resource::<ActiveCamera>().held());
    drag(&mut app, MouseButton::Left, Vec2::new(-90.0, 10.0));
    frame(&mut app, |world| {
        world.resource_mut::<ButtonInput<KeyCode>>().press(KeyCode::Digit2)
    });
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
        assert!(apply_command_line(
            &mut world.resource_mut::<ActiveCamera>(),
            "camera 2",
            now,
            120.0
        ));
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
    assert_eq!(
        transform(&mut app),
        drums().state().transform(),
        "following the cuts, the cut moves it"
    );
}

#[test]
fn cmd_s_saves_the_view_as_a_venue_preset_in_cameras_json() {
    let folder = std::env::temp_dir().join(format!("visualizer-3d-save-{}", std::process::id()));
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

/// The pane's input (`visualizer-3d --process-view`): what Studio sends becomes
/// the window's camera inputs, and moves the camera as they do.
mod pane {
    use super::*;
    use crate::controls::CameraInput;
    use crate::process_view::PanePointer;
    use architect_process_view::{Button, ViewInput};
    use std::time::{Duration, Instant};

    fn down(x: f32, y: f32, button: Button) -> ViewInput {
        ViewInput::PointerDown {
            x,
            y,
            button,
            mods: Vec::new(),
        }
    }

    fn to(x: f32, y: f32) -> ViewInput {
        ViewInput::PointerMove { x, y, mods: Vec::new() }
    }

    fn wheel(dx: f32, dy: f32, mods: Vec<&'static str>) -> ViewInput {
        ViewInput::Wheel {
            dx,
            dy,
            x: 0.0,
            y: 0.0,
            mods,
        }
    }

    #[test]
    fn a_drag_in_the_pane_orbits_pans_and_its_wheel_dollies() {
        let now = Instant::now();
        let mut pointer = PanePointer::default();
        assert!(pointer.input(&down(10.0, 10.0, Button::Primary), now).is_empty());
        assert_eq!(pointer.input(&to(130.0, -20.0), now), [CameraInput::Orbit { dx: 120.0, dy: -30.0 }]);
        pointer.input(
            &ViewInput::PointerUp {
                x: 0.0,
                y: 0.0,
                button: Button::Primary,
                mods: Vec::new(),
            },
            now,
        );
        assert!(pointer.input(&to(5.0, 5.0), now).is_empty(), "no button held: nothing");
        pointer.input(&down(0.0, 0.0, Button::Secondary), now + Duration::from_secs(1));
        assert_eq!(
            pointer.input(&to(80.0, 0.0), now),
            [CameraInput::Pan { dx: 80.0, dy: 0.0 }],
            "right-drag pans"
        );
        pointer.input(&down(0.0, 0.0, Button::Middle), now + Duration::from_secs(2));
        assert_eq!(
            pointer.input(&to(0.0, 40.0), now),
            [CameraInput::Pan { dx: 0.0, dy: 40.0 }],
            "middle-drag pans"
        );
        assert_eq!(
            pointer.input(&wheel(0.0, -100.0, Vec::new()), now),
            [CameraInput::Dolly { dy: -100.0 }],
            "a mouse wheel's notch dollies"
        );
        assert_eq!(
            pointer.input(&wheel(3.5, -7.25, Vec::new()), now),
            [CameraInput::Pan { dx: -3.5, dy: 7.25 }],
            "two fingers pan"
        );
        assert_eq!(
            pointer.input(&wheel(0.0, -6.0, vec!["Ctrl"]), now),
            [CameraInput::Dolly { dy: -6.0 }],
            "a pinch dollies"
        );
    }

    #[test]
    fn a_double_click_focuses_and_the_keys_pick_go_back_and_save() {
        let now = Instant::now();
        let mut pointer = PanePointer::default();
        pointer.input(&down(50.0, 60.0, Button::Primary), now);
        assert_eq!(
            pointer.input(&down(51.0, 60.0, Button::Primary), now + Duration::from_millis(200)),
            [CameraInput::FocusAt { x: 51.0, y: 60.0 }]
        );
        // The window's keymap sends what it bound, by name; a key itself is the keymap's.
        let key = |key: &str| ViewInput::Key {
            key: key.into(),
            down: true,
            modifiers: Vec::new(),
        };
        assert_eq!(
            pointer.input(&key(r#"{"action":"recall_camera","slot":2}"#), now),
            [CameraInput::Preset { slot: 2 }]
        );
        assert_eq!(pointer.input(&key(r#"{"action":"camera_back"}"#), now), [CameraInput::Back]);
        assert_eq!(
            pointer.input(&key(r#"{"action":"save_camera"}"#), now),
            [CameraInput::Save { slot: None }]
        );
        assert_eq!(
            pointer.input(&key(r#"{"action":"save_camera","slot":4}"#), now),
            [CameraInput::Save { slot: Some(4) }]
        );
        assert_eq!(
            pointer.input(&key(r#"{"action":"toggle_follow_cuts"}"#), now),
            [CameraInput::FollowCuts(None)]
        );
        assert!(pointer.input(&key("2"), now).is_empty(), "a bare key is the window's keymap's");
        assert!(
            pointer.input(&key(r#"{"action":"recall_camera","slot":12}"#), now).is_empty(),
            "no key for 12"
        );
    }

    #[test]
    fn the_viewers_own_window_reads_the_keymaps_stage_keys() {
        use crate::controls::{Held, key_action};
        use bevy::prelude::KeyCode;
        use lights::StageCameraAction as A;
        let none = Held::default();
        let ctrl = Held { ctrl: true, ..none };
        let alt = Held { alt: true, ..none };
        let meta = Held { meta: true, ..none };
        assert_eq!(key_action(KeyCode::Escape, none), Some(A::CameraBack));
        assert_eq!(key_action(KeyCode::KeyS, ctrl), Some(A::SaveCamera { slot: None }));
        assert_eq!(key_action(KeyCode::KeyS, meta), Some(A::SaveCamera { slot: None }));
        assert_eq!(key_action(KeyCode::KeyF, none), Some(A::ToggleFollowCuts));
        assert_eq!(key_action(KeyCode::Digit4, alt), Some(A::SaveCamera { slot: Some(4) }));
        assert_eq!(key_action(KeyCode::Digit0, ctrl), Some(A::SaveCamera { slot: Some(0) }));
        assert_eq!(key_action(KeyCode::Digit2, meta), None, "Cmd with a number is a window set");
        assert_eq!(key_action(KeyCode::Digit2, none), None, "a plain number is camera_keys'");
    }

    #[test]
    fn the_panes_drag_moves_the_camera_as_the_windows_does() {
        let mut app = viewer(None);
        let now = Instant::now();
        let mut pointer = PanePointer::default();
        pointer.input(&down(0.0, 0.0, Button::Primary), now);
        let inputs = pointer.input(&to(120.0, -30.0), now);
        app.world_mut().resource_mut::<CameraInputs>().0.extend(inputs);
        app.update();
        let mut expected = Orbit::from_state(&wide().state());
        expected.turn(120.0, -30.0);
        assert!(close(transform(&mut app).translation, expected.state().transform().translation));
    }
}

/// A view saved over cameras that don't read keeps them beside.
#[test]
fn cameras_that_dont_read_are_kept_when_a_view_is_saved() {
    let folder = std::env::temp_dir().join(format!("visualizer-3d-unread-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(Cameras::path(&folder), "{ \"presets\": [").unwrap();
    Cameras::default().save(&folder).unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.join("cameras.unread-1")).unwrap(),
        "{ \"presets\": ["
    );
    assert!(Cameras::load(&folder).unwrap().is_some());
    let _ = std::fs::remove_dir_all(&folder);
}
