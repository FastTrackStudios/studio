//! Free camera controls: the mouse, the wheel and a trackpad move the view
//! on screen, in the viewer's own window and in Studio's pane alike.
//!
//! - **Left-drag** orbits round the focus point (the view's look point),
//!   starting from wherever the view is: the active preset's eye and look.
//! - **Right- or middle-drag** pans; so does a two-finger trackpad scroll.
//! - **The wheel** dollies toward the focus point; so does a pinch, and a
//!   Ctrl-scroll.
//! - **Double-click** makes what's under the pointer the focus point.
//! - The keys are named actions ([`lights::StageCameraAction`]): **Esc**
//!   goes back exactly to the preset the view was on; a **number key**
//!   picks a preset (`camera::camera_keys`); **Cmd/Ctrl-S** saves the view
//!   as a preset of the venue's (`cameras.json`), on the first free number
//!   key; **Alt or Ctrl with a number** saves it on that key; **F** turns
//!   "follow cuts" on and off: off (the default), a show's cut leaves a
//!   view moved by hand where it is until a preset is picked. In Studio's
//!   pane the window's keymap decides them (its `stage` context) and sends
//!   the action ([`action_of_key`]); the viewer's own window reads them
//!   with [`key_action`].
//!
//! The window's input and the pane's (`process_view`) both become
//! [`CameraInput`]s in one [`CameraInputs`] queue; one system applies them
//! ([`apply_camera_input`]), on the app's clock.

use std::path::PathBuf;

use bevy::input::gestures::PinchGesture;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::picking::mesh_picking::ray_cast::{MeshRayCast, MeshRayCastSettings, RayCastVisibility};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::camera::{ActiveCamera, CameraPreset, CameraTarget, MainCamera, ProgrammeView, programme_is_separate};
use crate::orbit::Orbit;
use lights::StageCameraAction;

/// Two clicks this close together are a double-click.
pub const DOUBLE_CLICK_SECS: f32 = 0.4;

/// Pixels one line of a mouse wheel counts as.
const LINE: f32 = 40.0;

/// Pixels of dolly one unit of a pinch is.
const PINCH: f32 = 400.0;

/// One thing the hand did to the view.
#[derive(Debug, Clone, PartialEq)]
pub enum CameraInput {
    /// A left-drag, in logical pixels.
    Orbit { dx: f32, dy: f32 },
    /// A right- or middle-drag, or a two-finger scroll, in logical pixels.
    Pan { dx: f32, dy: f32 },
    /// The wheel: pixels, negative comes closer.
    Dolly { dy: f32 },
    /// A pinch: its magnification, positive comes closer.
    Pinch { by: f32 },
    /// A double-click at a point of the view, in logical pixels from its
    /// top left.
    FocusAt { x: f32, y: f32 },
    /// A number key's preset.
    Preset { slot: u8 },
    /// Esc: back to the preset.
    Back,
    /// Save the view: on `slot`'s key, else on the first free one.
    Save { slot: Option<u8> },
    /// "Follow cuts" on, off, or turned over.
    FollowCuts(Option<bool>),
}

impl From<StageCameraAction> for CameraInput {
    fn from(action: StageCameraAction) -> CameraInput {
        match action {
            StageCameraAction::RecallCamera { slot } => CameraInput::Preset { slot },
            StageCameraAction::CameraBack => CameraInput::Back,
            StageCameraAction::SaveCamera { slot } => CameraInput::Save { slot },
            StageCameraAction::ToggleFollowCuts => CameraInput::FollowCuts(None),
        }
    }
}

/// The modifier keys held with a key in the viewer's own window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub ctrl: bool,
    pub alt: bool,
    /// Cmd on a Mac, Super elsewhere.
    pub meta: bool,
}

/// The camera action a key pressed in the viewer's own window runs with
/// `held`: the factory keymap's `stage` context, read where there's no
/// keymap. Plain number keys are `camera::camera_keys`' (Shift there
/// dissolves), so not here; Cmd with a number is a window set's.
#[must_use]
pub fn key_action(key: KeyCode, held: Held) -> Option<StageCameraAction> {
    let slot = crate::camera::DIGIT_SLOTS.iter().find(|(k, _)| *k == key).map(|(_, slot)| *slot);
    let Held { ctrl, alt, meta } = held;
    match key {
        KeyCode::Escape if !(ctrl || alt || meta) => Some(StageCameraAction::CameraBack),
        KeyCode::KeyS if (ctrl || meta) && !alt => Some(StageCameraAction::SaveCamera { slot: None }),
        KeyCode::KeyF if !(ctrl || alt || meta) => Some(StageCameraAction::ToggleFollowCuts),
        _ if (ctrl || alt) && !meta => slot.map(|slot| StageCameraAction::SaveCamera { slot: Some(slot) }),
        _ => None,
    }
}

/// The camera action a pane's key names: the window's keymap sends the
/// action it bound as a key whose name is the action's JSON
/// (`{"action":"recall_camera","slot":2}`), the process view's input
/// having no other way. None for any other key (the keymap's, not ours).
#[must_use]
pub fn action_of_key(key: &str) -> Option<StageCameraAction> {
    serde_json::from_str::<StageCameraAction>(key)
        .ok()
        .filter(|action| action.is_valid())
}

/// What the hand did since the last frame, applied in order.
#[derive(Resource, Debug, Default)]
pub struct CameraInputs(pub Vec<CameraInput>);

/// The venue's folder, where a saved view goes (`cameras.json`).
#[derive(Resource, Debug, Clone, Default)]
pub struct VenueDir(pub Option<PathBuf>);

/// The window's pointer state between frames: where the last press was
/// and when, for a double-click.
#[derive(Resource, Debug, Default)]
pub struct WindowPointer {
    last_press: Option<(f32, Vec2)>,
}

/// The viewer's own window's mouse, wheel, trackpad and keys, as
/// [`CameraInput`]s.
#[expect(clippy::needless_pass_by_value, reason = "Bevy system params are taken by value")]
#[expect(clippy::too_many_arguments, reason = "one Bevy system reading each input it needs")]
pub fn window_camera_input(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut pinches: MessageReader<PinchGesture>,
    time: Res<Time>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut pointer: ResMut<WindowPointer>,
    mut inputs: ResMut<CameraInputs>,
) {
    let delta = motion.delta;
    if delta != Vec2::ZERO {
        if buttons.pressed(MouseButton::Left) {
            inputs.0.push(CameraInput::Orbit { dx: delta.x, dy: delta.y });
        } else if buttons.pressed(MouseButton::Right) || buttons.pressed(MouseButton::Middle) {
            inputs.0.push(CameraInput::Pan { dx: delta.x, dy: delta.y });
        }
    }
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    let alt = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    if scroll.delta != Vec2::ZERO {
        match scroll.unit {
            // A mouse wheel's notches dolly.
            MouseScrollUnit::Line => inputs.0.push(CameraInput::Dolly {
                dy: -scroll.delta.y * LINE,
            }),
            // A trackpad's two fingers pan; with Ctrl they dolly.
            MouseScrollUnit::Pixel if ctrl => inputs.0.push(CameraInput::Dolly { dy: -scroll.delta.y }),
            MouseScrollUnit::Pixel => inputs.0.push(CameraInput::Pan {
                dx: -scroll.delta.x,
                dy: -scroll.delta.y,
            }),
        }
    }
    for pinch in pinches.read() {
        inputs.0.push(CameraInput::Pinch { by: pinch.0 });
    }
    if buttons.just_pressed(MouseButton::Left)
        && let Some(at) = windows.iter().next().and_then(Window::cursor_position)
    {
        let now = time.elapsed_secs();
        match pointer.last_press {
            Some((then, there)) if now - then <= DOUBLE_CLICK_SECS && there.distance(at) < 6.0 => {
                inputs.0.push(CameraInput::FocusAt { x: at.x, y: at.y });
                pointer.last_press = None;
            }
            _ => pointer.last_press = Some((now, at)),
        }
    }
    let held = Held {
        ctrl,
        alt,
        meta: keys.any_pressed([KeyCode::SuperLeft, KeyCode::SuperRight]),
    };
    inputs.0.extend(
        keys.get_just_pressed()
            .filter_map(|key| key_action(*key, held))
            .map(CameraInput::from),
    );
}

/// The queued inputs applied to the view on screen.
#[expect(clippy::needless_pass_by_value, reason = "Bevy system params are taken by value")]
pub fn apply_camera_input(
    mut inputs: ResMut<CameraInputs>,
    mut active: ResMut<ActiveCamera>,
    time: Res<Time>,
    programme: Option<Res<ProgrammeView>>,
    venue: Option<Res<VenueDir>>,
    cameras: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
    mut ray_cast: MeshRayCast,
) {
    if inputs.0.is_empty() {
        return;
    }
    let now = time.elapsed_secs();
    let separate = programme_is_separate(programme.as_deref());
    for input in std::mem::take(&mut inputs.0) {
        let mut orbit = Orbit::from_state(&active.shown(now, separate));
        match input {
            CameraInput::Orbit { dx, dy } => orbit.turn(dx, dy),
            CameraInput::Pan { dx, dy } => orbit.pan(dx, dy),
            CameraInput::Dolly { dy } => orbit.zoom(dy),
            CameraInput::Pinch { by } => orbit.zoom(-by * PINCH),
            CameraInput::FocusAt { x, y } => {
                let Some(hit) = cameras.iter().next().and_then(|(camera, at)| {
                    let ray = camera.viewport_to_world(at, Vec2::new(x, y)).ok()?;
                    let settings = MeshRayCastSettings::default().with_visibility(RayCastVisibility::VisibleInView);
                    ray_cast.cast_ray(ray, &settings).first().map(|(_, hit)| hit.point)
                }) else {
                    continue;
                };
                let eye = active.shown(now, separate).eye;
                let mut state = active.shown(now, separate);
                state.look = hit;
                state.eye = eye;
                orbit = Orbit::from_state(&state);
            }
            CameraInput::Preset { slot } => {
                active.pick(&CameraTarget::Slot(slot), 0.0, now, 120.0);
                continue;
            }
            CameraInput::Back => {
                active.back_to_preset(now, separate);
                continue;
            }
            CameraInput::Save { slot } => {
                save_view(&mut active, now, separate, slot, venue.as_deref().and_then(|v| v.0.as_deref()));
                continue;
            }
            CameraInput::FollowCuts(on) => {
                active.follow_cuts = on.unwrap_or(!active.follow_cuts);
                tracing::info!(follow_cuts = active.follow_cuts, "visualizer-3d: follow cuts");
                continue;
            }
        }
        let mut state = orbit.state();
        let shown = active.shown(now, separate);
        state.ortho = shown.ortho;
        active.put_by_hand(state, separate);
    }
}

/// The view on screen saved as a preset of the venue's: "View <n>", on
/// `slot`'s key or the first free one, written to its `cameras.json`.
fn save_view(active: &mut ActiveCamera, now: f32, separate: bool, slot: Option<u8>, venue: Option<&std::path::Path>) {
    let state = active.shown(now, separate);
    let mut n = 1;
    while active.cameras.preset(&format!("View {n}")).is_some() {
        n += 1;
    }
    let name = format!("View {n}");
    let mut preset = CameraPreset::new(&name, state.eye.to_array(), state.look.to_array(), state.fov_deg);
    "saved from the viewer".clone_into(&mut preset.about);
    active.cameras.store(preset);
    let free = slot.or_else(|| {
        (0..10)
            .filter_map(crate::camera::slot_key)
            .find(|key| active.cameras.slot(*key, None).is_none_or(str::is_empty))
    });
    if let Some(key) = free {
        active.cameras.set_slot(key, &name);
    }
    match venue {
        Some(dir) => match active.cameras.save(dir) {
            Ok(()) => tracing::info!(camera.name = %name, camera.slot = ?free, "visualizer-3d: view saved"),
            Err(error) => tracing::warn!(%error, "visualizer-3d: the view was not written to the venue"),
        },
        None => tracing::warn!(camera.name = %name, "visualizer-3d: no venue folder to save the view in"),
    }
}
