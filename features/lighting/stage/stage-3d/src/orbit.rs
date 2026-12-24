//! The camera Studio's panel drags: turning, moving and coming closer
//! around a point. Old Studio's pane camera (`ignition/src/process_view.rs`,
//! `Orbit`), unchanged; its tests are in `src/tests/orbit.rs`.

use crate::camera::CameraState;
use bevy::math::Vec3;

/// A camera orbiting a point: what a drag in the pane turns, pans and
/// zooms. Z is up, as in the venue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Orbit {
    pub look: Vec3,
    /// Around Z, radians; 0 looks along +Y (from the house toward the stage).
    pub yaw: f32,
    /// Above the horizon, radians.
    pub pitch: f32,
    pub distance: f32,
    pub fov_deg: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            look: Vec3::new(0.0, 0.0, 1.0),
            yaw: 0.0,
            pitch: 0.25,
            distance: 10.0,
            fov_deg: 50.0,
        }
    }
}

#[expect(
    clippy::arithmetic_side_effects,
    reason = "Vec3 and f32 arithmetic is float and cannot panic or overflow"
)]
impl Orbit {
    /// Radians per logical pixel of drag.
    const TURN: f32 = 0.006;

    /// The orbit a camera state is on.
    #[must_use]
    pub fn from_state(state: &CameraState) -> Self {
        let offset = state.eye - state.look;
        let distance = offset.length().max(0.5);
        let pitch = (offset.z / distance).clamp(-1.0, 1.0).asin();
        // The eye sits *behind* the look point along the view direction.
        let yaw = (-offset.x).atan2(-offset.y);
        Self {
            look: state.look,
            yaw,
            pitch,
            distance,
            fov_deg: state.fov_deg,
        }
    }

    /// The camera state of this orbit.
    #[must_use]
    pub fn state(&self) -> CameraState {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let forward = Vec3::new(sy * cp, cy * cp, -sp);
        CameraState::new(self.look - forward * self.distance, self.look, self.fov_deg)
    }

    /// A drag that turns the camera around the look point.
    pub fn turn(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * Self::TURN;
        self.pitch = (self.pitch + dy * Self::TURN).clamp(-1.4, 1.5);
    }

    /// A drag that moves the look point in the view's plane.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        let per_pixel = self.distance * 0.0015;
        let (sy, cy) = self.yaw.sin_cos();
        let right = Vec3::new(cy, -sy, 0.0);
        self.look += right * (-dx * per_pixel) + Vec3::Z * (dy * per_pixel);
    }

    /// The wheel: closer for a scroll up (negative `dy`).
    pub fn zoom(&mut self, dy: f32) {
        self.distance = (self.distance * (1.0 + dy * 0.002)).clamp(0.5, 200.0);
    }
}
