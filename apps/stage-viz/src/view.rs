//! Camera framing presets.
//!
//! These are the same auto-framing rules the pre-Bevy renderer used —
//! they take a venue's bounds and place an eye/target pair, so they work
//! for any venue rather than being tuned to Norco's numbers. What changed
//! is the output: a `Transform` plus a vertical field of view for Bevy's
//! `Camera3d`, instead of a hand-built view-projection matrix.
//!
//! **The world is Z-up**, not Bevy's usual Y-up. That is the convention
//! the venue data, GDTF, and the lighting industry all use, and changing
//! it would mean remapping every fixture pose, every room object and
//! every beam aim on the way in. Bevy has no problem with it — nothing in
//! the renderer assumes an up axis — but it does mean every `looking_at`
//! here passes `Vec3::Z` as the up vector, and a Bevy example pasted in
//! unchanged will be sideways.

use bevy::prelude::*;

/// The camera positions the CLI can ask for by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewPreset {
    /// Front of house: near the back of the audience at standing height,
    /// looking at the rig — how the operator actually sees the room.
    House,
    /// Mid-stage looking back into the house — the performer's-eye view.
    Stage,
    /// Straight down. Pair with excluding the ceiling or it renders the
    /// roof and nothing else.
    Top,
}

impl ViewPreset {
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "house" => Some(Self::House),
            "stage" => Some(Self::Stage),
            "top" => Some(Self::Top),
            _ => None,
        }
    }

    #[must_use]
    pub const fn fov_y_deg(self) -> f32 {
        match self {
            Self::House => 60.0,
            Self::Stage => 65.0,
            Self::Top => 45.0,
        }
    }

    /// Where to put the camera for this preset, given the venue's bounds.
    #[must_use]
    pub fn transform(self, min: Vec3, max: Vec3) -> Transform {
        let (eye, target, up) = self.eye_target_up(min, max);
        Transform::from_translation(eye).looking_at(target, up)
    }

    /// The preset's eye and the point it looks at.
    #[must_use]
    pub fn eye_target(self, min: Vec3, max: Vec3) -> (Vec3, Vec3) {
        let (eye, target, _) = self.eye_target_up(min, max);
        (eye, target)
    }

    // `Vec3`'s `Add`/`Sub`/`Mul` are float component-wise ops with no
    // integer overflow to guard against — `arithmetic_side_effects`
    // fires on any operator-overloaded type, not just the primitive
    // integers the lint is really about (see docs/ops/clippy.md).
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "Vec3 arithmetic is float, component-wise, and cannot panic or overflow"
    )]
    fn eye_target_up(self, min: Vec3, max: Vec3) -> (Vec3, Vec3, Vec3) {
        let size = max - min;
        let center = (min + max) * 0.5;
        match self {
            Self::House => (
                Vec3::new(
                    size.x.mul_add(0.15, center.x),
                    size.y.mul_add(0.06, min.y),
                    size.z.mul_add(0.28, min.z),
                ),
                Vec3::new(center.x, center.y, size.z.mul_add(0.55, min.z)),
                Vec3::Z,
            ),
            Self::Stage => (
                Vec3::new(
                    center.x,
                    size.y.mul_add(-0.35, max.y),
                    size.z.mul_add(0.55, min.z),
                ),
                Vec3::new(
                    center.x,
                    size.y.mul_add(0.15, min.y),
                    size.z.mul_add(0.22, min.z),
                ),
                Vec3::Z,
            ),
            Self::Top => {
                let extent = size.length().max(4.0);
                (
                    Vec3::new(center.x, center.y, max.z + extent * 0.6),
                    Vec3::new(center.x, center.y, min.z),
                    // Looking straight down Z, so Z cannot also be the up
                    // vector — the look-at would be degenerate.
                    Vec3::Y,
                )
            }
        }
    }

    /// An eye and the point it looks at that frame every one of `points`
    /// (a rig's fixtures) from the house: the house preset's side and
    /// height over them, back far enough that the sphere round them fits a
    /// view `fov_y_deg` high and `aspect` wide. `None` for no points.
    /// What a still is taken from when nothing else is asked (#1149: the
    /// house view cut the tree pars off).
    #[must_use]
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "Vec3 arithmetic is float, component-wise, and cannot panic or overflow"
    )]
    pub fn frame_points(points: &[Vec3], fov_y_deg: f32, aspect: f32) -> Option<(Vec3, Vec3)> {
        let first = *points.first()?;
        let (min, max) = points.iter().fold((first, first), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        let centre = (min + max) * 0.5;
        let radius = points.iter().map(|p| p.distance(centre)).fold(0.5_f32, f32::max);
        let (eye, target) = Self::House.eye_target(min, max);
        let toward = (eye - target).try_normalize().unwrap_or(Vec3::new(0.0, -1.0, 0.3).normalize());
        let half_high = (fov_y_deg.to_radians() * 0.5).max(0.1);
        let half_wide = (half_high.tan() * aspect.max(0.1)).atan();
        let half = half_high.min(half_wide);
        let distance = radius / half.sin() * 1.1;
        Some((centre + toward * distance, centre))
    }

    /// Frames an arbitrary eye/target pair instead of a preset.
    ///
    /// Presets answer "how does the room read"; this answers "what does
    /// *that* look like", which is what checking a piece of set dressing
    /// or one fixture's aim actually needs. Same up vector and the same
    /// room-sized far plane, so it composes with everything else.
    #[must_use]
    pub fn free_transform(eye: Vec3, target: Vec3) -> Transform {
        Transform::from_translation(eye).looking_at(target, Vec3::Z)
    }

    /// Far plane, sized to the room so a large venue does not clip.
    #[must_use]
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "Vec3 subtraction is float, component-wise, and cannot panic or overflow"
    )]
    pub fn far(self, min: Vec3, max: Vec3) -> f32 {
        (max - min).length().max(4.0).mul_add(4.0, 10.0)
    }
}

