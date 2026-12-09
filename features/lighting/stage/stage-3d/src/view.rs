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

    /// Where `point` lands on a view from `eye` looking at `target`, `fov_y_deg`
    /// high and `aspect` wide: x and y from -1 to 1 across and up the view
    /// (beyond them: out of it), and its depth along the view; `None`
    /// behind the eye.
    #[must_use]
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "Vec3 arithmetic is float, component-wise, and cannot panic or overflow"
    )]
    pub fn project(eye: Vec3, target: Vec3, fov_y_deg: f32, aspect: f32, point: Vec3) -> Option<(f32, f32, f32)> {
        let forward = (target - eye).try_normalize()?;
        let right = forward.cross(Vec3::Z).try_normalize()?;
        let up = right.cross(forward);
        let v = point - eye;
        let depth = v.dot(forward);
        if depth <= 0.05 {
            return None;
        }
        let tan_y = (fov_y_deg.to_radians() * 0.5).tan();
        Some((v.dot(right) / (depth * tan_y * aspect), v.dot(up) / (depth * tan_y), depth))
    }

    /// An eye, the point it looks at and the view's height (degrees) that
    /// frame a rig (`points`, its fixtures' places) in the room `room` (its
    /// least and most corner), `aspect` wide, looking at the middle of the
    /// rig. Of the eyes inside the room, house left of the rig (out of the
    /// beams of movers aimed at the audience) on the audience's half, at or
    /// a little above standing height (2.2 m, 2.8 m over the floor), at
    /// least 1.5 m from every fixture, and of views 60° to 90° high: the one
    /// with every fixture in view, the rig across 50% to 90% of the width
    /// (70% best), fixtures that are apart in the room apart on the picture
    /// (none hiding another), then the narrowest view. `None` for no points. What a still is taken from when
    /// nothing else is asked (#1149: the house view cut the tree pars off; a
    /// sphere round the rig put the eye outside the room, the rig a smudge in
    /// the haze; an eye at the back corner lined Room 138's two trees up,
    /// one behind the other, and stood in the movers' beams).
    #[must_use]
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "Vec3 arithmetic is float, component-wise, and cannot panic or overflow"
    )]
    pub fn frame_rig(points: &[Vec3], room: (Vec3, Vec3), aspect: f32) -> Option<(Vec3, Vec3, f32)> {
        let first = *points.first()?;
        let (min, max) = points.iter().fold((first, first), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        let target = (min + max) * 0.5;
        let (room_min, room_max) = room;
        // Pairs of fixtures half a metre or more apart in the room.
        let apart: Vec<(usize, usize)> = (0..points.len())
            .flat_map(|a| ((a + 1)..points.len()).map(move |b| (a, b)))
            .filter(|(a, b)| points[*a].distance(points[*b]) >= 0.5)
            .collect();
        // Where the eye may stand: to the side of the rig (out of the beams
        // of movers aimed at the audience, which run inside its width) when
        // the room has the space, and on the audience's half: two metres in
        // front of a rig's house end when it reaches into the house (from
        // further back, Room 138's two trees line up one behind the other),
        // else up to six metres in front of its middle.
        let side = max.x + 0.5;
        let side = if side < room_max.x - 0.4 { side } else { target.x };
        let back = if target.y - min.y > 3.0 { min.y + 2.0 } else { target.y - 6.0 };
        let back = back.max(room_min.y + 0.4);
        let cost = |eye: Vec3, fov: f32| -> Option<f32> {
            if eye.x < side || eye.y > target.y || eye.y < back || points.iter().any(|p| p.distance(eye) < 1.5) {
                return None;
            }
            let on: Option<Vec<(f32, f32, f32)>> = points.iter().map(|p| Self::project(eye, target, fov, aspect, *p)).collect();
            let on = on?;
            if on.iter().any(|(x, y, _)| x.abs() > 0.88 || y.abs() > 0.85) {
                return None;
            }
            let (lo, hi) = on.iter().fold((f32::MAX, f32::MIN), |(lo, hi), (x, _, _)| (lo.min(*x), hi.max(*x)));
            let across = (hi - lo) / 2.0;
            if !(0.5..=0.9).contains(&across) {
                return None;
            }
            // Under 4% of the width apart on the picture: one hides another.
            let stacked = apart.iter().filter(|(a, b)| (on[*a].0 - on[*b].0).hypot((on[*a].1 - on[*b].1) / aspect) < 0.04).count();
            let stacked = stacked as f32 * 0.05;
            Some((across - 0.7).abs() + stacked + (fov - 60.0) / 240.0)
        };
        let mut best: Option<(f32, Vec3, f32)> = None;
        for fov in [60.0_f32, 70.0, 80.0, 90.0] {
            for height in [2.2_f32, 2.8] {
                let z = (room_min.z + height).min(room_max.z - 0.3);
                for ix in 0..8 {
                    for iy in 0..=20 {
                        // House left (+x) of the rig's middle, to the side
                        // wall; the room's depth, front to back.
                        let x = side + (room_max.x - 0.4 - side) * (0.3 + 0.1 * ix as f32);
                        let y = back + (target.y - back) * iy as f32 / 20.0;
                        let eye = Vec3::new(x, y, z);
                        if let Some(c) = cost(eye, fov)
                            && best.is_none_or(|(b, _, _)| c < b)
                        {
                            best = Some((c, eye, fov));
                        }
                    }
                }
            }
        }
        Some(match best {
            Some((_, eye, fov)) => (eye, target, fov),
            None => (Self::House.eye_target(room_min, room_max).0, target, Self::House.fov_y_deg()),
        })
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

