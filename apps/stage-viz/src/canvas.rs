//! Screen canvases and slices — one image across several panels.
//!
//! Resolume's model, and the thing QLC+ has no answer for: its video is
//! one window per function pinned to a screen index, so two screens
//! showing one file means two decoders and no relationship between them.
//!
//! A **canvas** is a source. A **slice** is the piece of it one physical
//! panel shows, derived from where that panel actually is in the room —
//! not from an equal division. That distinction is not fussiness at
//! Norco: the three back-wall TVs are 1.33 m, 1.44 m and 1.33 m wide
//! with gaps between them, so equal thirds would stretch the middle and
//! squeeze the outsides, and a face spanning all three would have a step
//! in it at every bezel.
//!
//! Gaps count. The canvas spans the full physical extent of its panels
//! including the wall between them, so the image continues *behind* the
//! bezels the way it would on one big screen. That is what makes a
//! spanned image read as one image rather than three cropped ones.

use crate::venue::GeometryRecord;
use bevy::prelude::*;
use std::collections::HashMap;

/// The piece of a canvas one panel shows, in UV space.
#[derive(Debug, Clone, Copy, PartialEq)]
// r[impl files.venue.screens] - slices are derived from real panel geometry, not stored
pub struct Slice {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
}

impl Slice {
    /// The whole canvas — what a panel that is its own canvas shows.
    pub const FULL: Self = Self {
        u0: 0.0,
        v0: 0.0,
        u1: 1.0,
        v1: 1.0,
    };

    /// UVs for a unit quad, in Bevy's `Rectangle` vertex order:
    /// **top-right, top-left, bottom-left, bottom-right** (see
    /// `bevy_mesh::primitives::dim2::RectangleMeshBuilder`).
    ///
    /// This used to assume top-left first, which is one vertex out —
    /// and one vertex out on a quad is the picture rolled ninety
    /// degrees on every screen in the room, a test card reading
    /// top-to-bottom. V is flipped relative to world Z because texture V
    /// grows downward.
    #[must_use]
    pub fn uvs(&self) -> [[f32; 2]; 4] {
        [
            [self.u1, 1.0 - self.v1],
            [self.u0, 1.0 - self.v1],
            [self.u0, 1.0 - self.v0],
            [self.u1, 1.0 - self.v0],
        ]
    }
}

impl Slice {
    /// This slice, of a source **cover-fitted** to its canvas.
    ///
    /// A canvas is three TVs wide and one high; a clip is 16:9. Mapping
    /// the whole clip onto the whole canvas squashes it to a strip that
    /// reads as rotated. Cover-fitting scales the source uniformly until
    /// it fills the canvas and crops what overflows, centred — so a
    /// wide canvas shows the middle band of the clip and a tall one the
    /// middle column, and nothing is ever stretched. `canvas_aspect` and
    /// `source_aspect` are width over height.
    // r[impl files.venue.canvases] - a canvas shows a centred crop of its source, never a stretch
    #[must_use]
    pub fn cover(self, canvas_aspect: f32, source_aspect: f32) -> Self {
        self.cover_at(canvas_aspect, source_aspect, 0.5)
    }

    /// `cover`, with the crop centred on `focus` (0 = the source's top
    /// or left edge, 1 = its bottom or right) rather than its middle —
    /// so a wide canvas can show the band with the face in it. The band
    /// is kept inside the source, so a focus near an edge pins to it.
    #[must_use]
    pub fn cover_at(self, canvas_aspect: f32, source_aspect: f32, focus: f32) -> Self {
        // `!(x > 0.0)`, not `x <= 0.0`: the negated form is the one that
        // also catches NaN, which is exactly what this guard is for —
        // an aspect comes from a division by a dimension that may be
        // zero, and NaN must bail out rather than fall through into the
        // maths below.
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        if !(canvas_aspect > 0.0) || !(source_aspect > 0.0) {
            return self;
        }
        let focus = focus.clamp(0.0, 1.0);
        let band = |t: f32, f: f32| {
            let centre = focus.clamp(f * 0.5, f.mul_add(-0.5, 1.0));
            (t - 0.5).mul_add(f, centre)
        };
        if source_aspect < canvas_aspect {
            // The source is taller than the canvas: full width, a
            // horizontal band of the source's height.
            let f = source_aspect / canvas_aspect;
            Self {
                u0: self.u0,
                u1: self.u1,
                v0: band(self.v0, f),
                v1: band(self.v1, f),
            }
        } else {
            let f = canvas_aspect / source_aspect;
            Self {
                u0: band(self.u0, f),
                u1: band(self.u1, f),
                v0: self.v0,
                v1: self.v1,
            }
        }
    }
}

/// Each canvas's aspect, width over height, from the panels' real
/// geometry — a lone panel's own size, or the bounding box of a group.
#[must_use]
pub fn canvas_aspects(screens: &[GeometryRecord]) -> HashMap<String, f32> {
    let mut groups: HashMap<&str, Vec<&GeometryRecord>> = HashMap::new();
    for screen in screens {
        groups.entry(screen.canvas_name()).or_default().push(screen);
    }
    groups
        .into_iter()
        .map(|(canvas, members)| {
            let x0 = members
                .iter()
                .map(|m| m.size.x.mul_add(-0.5, m.position.x))
                .fold(f32::INFINITY, f32::min);
            let x1 = members
                .iter()
                .map(|m| m.size.x.mul_add(0.5, m.position.x))
                .fold(f32::NEG_INFINITY, f32::max);
            let z0 = members
                .iter()
                .map(|m| m.position.z)
                .fold(f32::INFINITY, f32::min);
            let z1 = members
                .iter()
                .map(|m| m.position.z + m.size.y)
                .fold(f32::NEG_INFINITY, f32::max);
            let aspect = (x1 - x0).max(f32::EPSILON) / (z1 - z0).max(f32::EPSILON);
            (canvas.to_string(), aspect)
        })
        .collect()
}

/// Works out each screen's slice of its canvas.
///
/// Panels are grouped by canvas name, and each group's bounding box in
/// the room becomes the canvas. A panel's slice is its own extent within
/// that box.
///
/// The horizontal axis is whichever of X or Y the group actually spans —
/// a back wall runs along X, a side wall along Y, and asking which one
/// moved is more honest than assuming. A single-panel canvas is always
/// the whole image, so a lone screen never gets a degenerate slice out
/// of a zero-width bounding box.
// r[impl files.venue.screens]
// r[impl files.venue.canvases] - the venue decides how many panels a canvas has and how wide each is
pub fn slices(screens: &[GeometryRecord]) -> HashMap<String, Slice> {
    let mut groups: HashMap<&str, Vec<&GeometryRecord>> = HashMap::new();
    for screen in screens {
        groups.entry(screen.canvas_name()).or_default().push(screen);
    }

    let mut out = HashMap::new();
    for (_, members) in groups {
        if members.len() < 2 {
            for m in members {
                out.insert(m.name.clone(), Slice::FULL);
            }
            continue;
        }

        // Extents of every panel, in world space. A panel's `position`
        // is its bottom edge and its `size.x` its width along its own
        // facing, so the span is taken about the centre.
        let spans: Vec<(f32, f32, f32, f32)> = members
            .iter()
            .map(|m| {
                let p = m.position.to_vec3();
                let half = m.size.x * 0.5;
                (p.x - half, p.x + half, p.z, p.z + m.size.y)
            })
            .collect();

        let x0 = spans.iter().map(|s| s.0).fold(f32::INFINITY, f32::min);
        let x1 = spans.iter().map(|s| s.1).fold(f32::NEG_INFINITY, f32::max);
        let z0 = spans.iter().map(|s| s.2).fold(f32::INFINITY, f32::min);
        let z1 = spans.iter().map(|s| s.3).fold(f32::NEG_INFINITY, f32::max);
        let width = (x1 - x0).max(f32::EPSILON);
        let height = (z1 - z0).max(f32::EPSILON);

        for (m, (mx0, mx1, mz0, mz1)) in members.iter().zip(&spans) {
            out.insert(
                m.name.clone(),
                Slice {
                    u0: (mx0 - x0) / width,
                    u1: (mx1 - x0) / width,
                    v0: (mz0 - z0) / height,
                    v1: (mz1 - z0) / height,
                },
            );
        }
    }
    out
}

/// A quad carrying a canvas slice's UVs rather than the default 0..1.
#[must_use]
pub fn sliced_quad(slice: Slice) -> Mesh {
    let mut mesh = Mesh::from(Rectangle::new(1.0, 1.0));
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, slice.uvs().to_vec());
    mesh
}

