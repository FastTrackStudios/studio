//! GDTF 3D Geometry-tree import — real fixture geometry (yoke/head/beam as
//! separate transformable nodes, each with a real primitive shape and
//! dimensions from the manufacturer's own published profile).
//!
//! Instead of `fixture_profile.rs`'s single QLC+ placeholder mesh plus a
//! heuristic Z-split (`fixture_profile.rs::MOVING_HEAD_SPLIT_Z` — a
//! vertex-histogram guess, since the placeholder mesh has no real
//! yoke/head boundary to read).
//!
//! This is the piece every prior GDTF/OFL slice in
//! `docs/research/lighting-console-landscape.md` flagged as "biggest value,
//! not started."
//!
//! Required patching the vendored `gdtf` crate (`crates/gdtf-vendored`,
//! see its `PATCH-NOTES.md`) — the upstream `Matrix` type (every
//! `<Geometry>` node's `Position`) has no public accessor for its values
//! at all, so reading a geometry tree's actual placement was impossible
//! through the published API.
//!
//! Real GDTF files use `<Axis>` geometry nodes for pan/tilt joints (per
//! the official spec example — `mvrdevelopment/spec/examples/geometry.md`
//! "Basic Moving Head": `Base(Geometry) -> Yoke(Axis) -> Head(Axis) ->
//! Beam(Beam)`), and a `<DMXChannel>`'s `Geometry` attribute names which
//! node a Pan/Tilt/other attribute actually rotates — not always the
//! whole fixture, and not always "the mesh's upper half" the way the
//! heuristic split assumes. That association is what this module reads
//! (`is_pan`/`is_tilt` on each node) so the live pan/tilt composition in
//! `scene.rs`/`fixture_profile.rs` can eventually target the *real*
//! joint instead of a guess, the same way `Shape::Mesh::split_z` does for
//! the placeholder mesh today.
//!
//! Shapes come from three sources, in order: a real 3D model file the
//! profile ships (`Model::file` -> `models/gltf/<file>.glb`, loaded by
//! `bevy_gltf` through the `gdtf://` source in `gdtf_assets.rs`, falling
//! back to `models/3ds/<file>.3ds`, decoded by `gdtf_mesh.rs`), one of
//! the spec's own standard primitive meshes (`PrimitiveType::Base/Yoke/
//! Head/Scanner/Conventional/...`, embedded from `assets/gdtf-primitives/`),
//! or a procedural Cube/Cylinder/Sphere. Whatever the source, the mesh is
//! scaled to the `<Model>`'s declared Length/Width/Height — the spec
//! (gdtf-spec.md, "3D Models") says those dimensions always govern, no
//! matter how the file itself is scaled. A GLB keeps the materials it
//! ships; a 3DS carries none and is drawn in the venue's fixture material.

use bevy::math::{Mat3, Quat, Vec3};
use bevy::prelude::*;
use gdtf::geometry::{AnyGeometry, Geometry};
use gdtf::model::PrimitiveType;
// `Name` is aliased because Bevy's prelude has one too, and this module
// uses both — the GDTF one to read a node's declared name, Bevy's to
// label the entity spawned for it.
use gdtf::GdtfFile;
use gdtf::values::{Matrix, Name as GdtfName};
use gdtf::{Model3Detail, Model3Format, ResourceMap};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

use crate::gdtf_mesh::{RawMesh, glb_bounds, parse_3ds};
use crate::num::f32_of_f64;

/// A real fixture-shape node, one per `<Geometry>`/`<Axis>`/`<Beam>` XML
/// element, in the mesh's own local frame (matches `ObjMesh`'s convention:
///
/// local -Z is the beam/aim direction — GDTF's own coordinate convention
/// turned out to already agree, translations run consistently along -Z from
/// base to beam in every real example checked, so no axis remap is applied
/// here the way the QLC+ COLLADA import needed one).
pub struct GdtfNode {
    pub name: String,
    pub shape: GdtfShape,
    pub local_pos: Vec3,
    pub local_rot: Quat,
    /// True if a `<DMXChannel>` with a `Pan` attribute names this node in
    /// its `Geometry` reference — a live pan reading should rotate this
    /// node (and everything under it), not the whole fixture or a
    /// guessed split point.
    pub is_pan: bool,
    /// Same as `is_pan`, for `Tilt`.
    pub is_tilt: bool,
    /// True for a `<Beam>` node: the spec's own marker for where the
    /// light leaves the fixture ("the position of the fixture's light
    /// output (usually the position of the lens)"), firing along the
    /// node's -Z. Only these become emitters — a `<Geometry>` with no
    /// model (a DMX socket, a power inlet) also draws nothing, and used
    /// to be mistaken for one.
    pub is_beam: bool,
    pub children: Vec<Self>,
}

impl GdtfNode {
    /// Every `<Beam>` node's pose in the fixture root's frame, in
    /// document order: where each emitter sits and which way it fires
    /// with every joint at rest.
    #[must_use]
    pub fn beam_poses(&self) -> Vec<(Vec3, Quat)> {
        let mut out = Vec::new();
        self.collect_beams(Vec3::ZERO, Quat::IDENTITY, &mut out);
        out
    }

    // `Vec3`/`Quat` composition below is float, component-wise math with
    // no integer overflow to guard against — `arithmetic_side_effects`
    // fires on any operator-overloaded type, not just the primitive
    // integers the lint is really about (see docs/ops/clippy.md, and the
    // same precedent in `view.rs::eye_target_up`).
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "Vec3/Quat composition is float and cannot panic or overflow"
    )]
    fn collect_beams(&self, parent_pos: Vec3, parent_rot: Quat, out: &mut Vec<(Vec3, Quat)>) {
        let pos = parent_pos + parent_rot * self.local_pos;
        let rot = parent_rot * self.local_rot;
        if self.is_beam {
            out.push((pos, rot));
        }
        for c in &self.children {
            c.collect_beams(pos, rot, out);
        }
    }

    /// Where a bar's cells hang: the lowest node every `<Beam>` in the
    /// tree sits under, as its index in pre-order (the order
    /// `spawn_gdtf_tree` spawns entities in), with each cell's pose in
    /// that node's own frame. `None` for a tree with no beam at all.
    ///
    /// The lowest common ancestor rather than a direct parent because a
    /// file is free to group its cells — the Ultra Bar (and every
    /// generated bar that borrows its geometry) nests twelve cells in
    /// pairs, two levels down. A bar's one emitter is spawned under this
    /// node so the strip is carried by the same transform tree as the
    /// cells it stands in for: whatever joint or display scale moves
    /// the cells moves the strip.
    // r[impl viz.one-emitter-tree] - a bar's strip hangs where its cells hang
    pub fn bar_cells(&self) -> Option<(usize, Vec<(Vec3, Quat)>)> {
        let mut paths: Vec<Vec<usize>> = Vec::new();
        self.collect_beam_paths(&mut Vec::new(), &mut paths);
        let mut prefix = paths.first()?.clone();
        for path in paths.iter().skip(1) {
            let common = prefix.iter().zip(path).take_while(|(a, b)| a == b).count();
            prefix.truncate(common);
        }
        let mut node = self;
        let mut index = 0usize;
        for &child in &prefix {
            // `child` is always a valid index into `node.children` — it
            // came from `collect_beam_paths` enumerating this same
            // `children` list — so the `get`/`break` below never actually
            // takes the empty branch; it is the `get`-over-`[]` idiom
            // (docs/ops/clippy.md) rather than a real fallback path.
            index = index.saturating_add(1).saturating_add(
                node.children
                    .iter()
                    .take(child)
                    .map(Self::len)
                    .sum::<usize>(),
            );
            let Some(next) = node.children.get(child) else {
                break;
            };
            node = next;
        }
        let mut cells = Vec::new();
        for c in &node.children {
            c.collect_beams(Vec3::ZERO, Quat::IDENTITY, &mut cells);
        }
        if node.is_beam {
            cells.insert(0, (Vec3::ZERO, Quat::IDENTITY));
        }
        Some((index, cells))
    }

    fn collect_beam_paths(&self, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if self.is_beam {
            out.push(path.clone());
        }
        for (i, c) in self.children.iter().enumerate() {
            path.push(i);
            c.collect_beam_paths(path, out);
            path.pop();
        }
    }

    /// Nodes in this subtree, itself included.
    fn len(&self) -> usize {
        self.children
            .iter()
            .map(Self::len)
            .sum::<usize>()
            .saturating_add(1)
    }

    /// Scales the whole tree about the root — every placement and every
    /// drawn part — for a profile the venue wants shown larger than
    /// life. Emitters move with their parts, so a beam still leaves the
    /// lens.
    // r[impl viz.gdtf-aliases] - a display scale is applied to the tree, not the spec
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "Vec3 *= is float, component-wise, and cannot panic or overflow"
    )]
    pub fn scale_by(&mut self, factor: f32) {
        self.local_pos *= factor;
        match &mut self.shape {
            GdtfShape::Box { size } => *size *= factor,
            GdtfShape::Cylinder { height, radius } => {
                *height *= factor;
                *radius *= factor;
            }
            GdtfShape::Mesh(mesh) => {
                if let Some(p) =
                    mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
                        .and_then(|a| match a {
                            bevy::mesh::VertexAttributeValues::Float32x3(v) => Some(v),
                            _ => None,
                        })
                {
                    for v in p.iter_mut() {
                        v[0] *= factor;
                        v[1] *= factor;
                        v[2] *= factor;
                    }
                }
            }
            GdtfShape::Gltf { scale, .. } => *scale *= factor,
            GdtfShape::None => {}
        }
        for c in &mut self.children {
            c.scale_by(factor);
        }
    }

    /// The axis-aligned bounds of everything this tree draws, in the
    /// fixture root's frame with every joint at rest — the assembled
    /// fixture's physical box. `None` when nothing is drawn.
    #[must_use]
    pub fn assembled_bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut acc: Option<(Vec3, Vec3)> = None;
        self.collect_bounds(Vec3::ZERO, Quat::IDENTITY, &mut acc);
        acc
    }

    #[expect(
        clippy::arithmetic_side_effects,
        reason = "Vec3/Quat composition is float and cannot panic or overflow"
    )]
    fn collect_bounds(&self, parent_pos: Vec3, parent_rot: Quat, acc: &mut Option<(Vec3, Vec3)>) {
        let pos = parent_pos + parent_rot * self.local_pos;
        let rot = parent_rot * self.local_rot;
        let corners: Option<[Vec3; 8]> = match &self.shape {
            GdtfShape::Box { size } => Some(box_corners(-*size * 0.5, *size * 0.5)),
            // Laid over onto Z, the way `spawn_gdtf_tree` draws it.
            GdtfShape::Cylinder { height, radius } => Some(box_corners(
                Vec3::new(-radius, -radius, -height * 0.5),
                Vec3::new(*radius, *radius, height * 0.5),
            )),
            GdtfShape::Mesh(mesh) => mesh
                .attribute(Mesh::ATTRIBUTE_POSITION)
                .and_then(|a| a.as_float3())
                .map(|p| {
                    p.iter().map(|v| Vec3::from(*v)).fold(
                        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
                        |(lo, hi), v| (lo.min(v), hi.max(v)),
                    )
                })
                .map(|(lo, hi)| box_corners(lo, hi)),
            GdtfShape::Gltf { lo, hi, scale, .. } => Some(box_corners(*lo * *scale, *hi * *scale)),
            GdtfShape::None => None,
        };
        if let Some(corners) = corners {
            for c in corners {
                let w = pos + rot * c;
                *acc = Some(match *acc {
                    Some((lo, hi)) => (lo.min(w), hi.max(w)),
                    None => (w, w),
                });
            }
        }
        for c in &self.children {
            c.collect_bounds(pos, rot, acc);
        }
    }
}

const fn box_corners(lo: Vec3, hi: Vec3) -> [Vec3; 8] {
    [
        Vec3::new(lo.x, lo.y, lo.z),
        Vec3::new(hi.x, lo.y, lo.z),
        Vec3::new(lo.x, hi.y, lo.z),
        Vec3::new(hi.x, hi.y, lo.z),
        Vec3::new(lo.x, lo.y, hi.z),
        Vec3::new(hi.x, lo.y, hi.z),
        Vec3::new(lo.x, hi.y, hi.z),
        Vec3::new(hi.x, hi.y, hi.z),
    ]
}

pub enum GdtfShape {
    Box {
        size: Vec3,
    },
    Cylinder {
        height: f32,
        radius: f32,
    },
    /// A real triangle mesh — decoded from the profile's own model file
    /// or from one of the spec's standard primitives — already scaled to
    /// the `<Model>` dimensions and in the node's local Z-up frame.
    /// Cloned into the asset store each time the fixture is spawned.
    Mesh(Mesh),
    /// The profile's own GLB, loaded by `bevy_gltf` from the `.gdtf` zip
    /// (`gdtf_assets.rs`) when the fixture is spawned. `asset` is its
    /// asset path; `lo..hi` its extent in the node's Z-up frame as the
    /// file has it, and `scale` the per-axis fit of that extent to the
    /// `<Model>` dimensions — the drawn part spans `lo * scale..hi *
    /// scale`, and a box of that size stands in until the load lands.
    Gltf {
        asset: String,
        lo: Vec3,
        hi: Vec3,
        scale: Vec3,
    },
    /// A `<Beam>` node (the light-exit point) or any geometry with no
    /// resolvable primitive (an `Undefined`/real-mesh-only model this
    /// slice doesn't import) — present in the tree for its transform and
    /// pan/tilt association, nothing drawn for it directly.
    None,
}

pub struct GdtfFixture {
    pub fixture_type_name: String,
    pub dmx_mode_name: String,
    pub root: GdtfNode,
    /// The first `<Beam>` node's `BeamAngle` (full angle, degrees), when
    /// the file states one above zero. The profile is the single source
    /// of truth for how wide a fixture's light is: a patch's own angle
    /// is only consulted when no profile resolves at all.
    // r[impl viz.profile-optics] - the profile's <Beam> angles are the emitter's
    pub beam_angle_deg: Option<f32>,
    /// The same node's `FieldAngle` (full, degrees) when it states one
    /// wider than the beam angle — the 10% edge, where the beam angle is
    /// the 50% edge. `None` when the file repeats the beam angle or
    /// leaves the default: the visualizer then assumes twice the beam,
    /// which is where an LED par's field typically lands.
    pub field_angle_deg: Option<f32>,
    /// The same node's `LuminousFlux` in lumens and `BeamRadius` in
    /// metres: what the fixture puts out and how wide its lens is.
    pub photometry: Option<BeamPhotometry>,
}

/// What a `<Beam>` node says about its light besides its angles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeamPhotometry {
    /// `LuminousFlux`, lumens.
    pub flux: f32,
    /// `BeamRadius`, metres: the radius of the lens the beam leaves by.
    pub lens_radius: f32,
}

impl GdtfFixture {
    /// Beam and field angles as full angles in degrees — the field
    /// assumed at twice the beam when the file has no wider one. `None`
    /// when the file states no beam angle.
    // r[impl viz.profile-optics] - field is 2x beam when the file has none
    #[must_use]
    pub fn optics(&self) -> Option<(f32, f32)> {
        let beam = self.beam_angle_deg?;
        Some((beam, self.field_angle_deg.unwrap_or(beam * 2.0)))
    }
}

/// The first `<Beam>` in the tree with a positive `BeamAngle`, with its
/// `FieldAngle` when that is genuinely wider.
fn first_beam_angles(g: &Geometry) -> Option<(f32, Option<f32>)> {
    if let Geometry::Beam(b) = g
        && b.beam_angle > 0.1
    {
        let field = (b.field_angle > b.beam_angle + 0.1).then_some(f32_of_f64(b.field_angle));
        return Some((f32_of_f64(b.beam_angle), field));
    }
    g.children().iter().find_map(first_beam_angles)
}

/// The first lit `<Beam>`'s flux and lens radius.
fn first_beam_photometry(g: &Geometry) -> Option<BeamPhotometry> {
    if let Geometry::Beam(b) = g
        && b.beam_angle > 0.1
    {
        return Some(BeamPhotometry {
            flux: f32_of_f64(b.luminous_flux),
            lens_radius: f32_of_f64(b.beam_radius),
        });
    }
    g.children().iter().find_map(first_beam_photometry)
}

/// Reads a `.gdtf` file and builds the real geometry tree for one DMX
/// mode. `mode_name`, when `None`, picks the file's first mode — same
/// convention as `gdtf_import::import_channel_map`.
///
/// # Errors
///
/// If the file can't be opened, isn't a valid GDTF zip, or names a mode
/// that doesn't exist in it.
pub fn import_geometry(path: &Path, mode_name: Option<&str>) -> anyhow::Result<GdtfFixture> {
    import_geometry_from(path, File::open(path)?, mode_name)
}

/// [`import_geometry`] over the file's bytes from anywhere (a browser's
/// fetch): `path` is still the name its models are addressed by
/// (`gdtf://`, which [`crate::gdtf_assets::hold_archive`] answers).
///
/// # Errors
///
/// As [`import_geometry`], less opening the file.
pub fn import_geometry_from<R: std::io::Read + std::io::Seek + 'static>(path: &Path, file: R, mode_name: Option<&str>) -> anyhow::Result<GdtfFixture> {
    let mut gdtf =
        GdtfFile::new(file).map_err(|e| anyhow::anyhow!("failed to parse GDTF file: {e}"))?;
    let GdtfFile {
        description,
        resources,
    } = &mut gdtf;

    let fixture_type = description
        .fixture_types
        .first()
        .ok_or_else(|| anyhow::anyhow!("GDTF file defines no fixture types"))?;

    let mode = match mode_name {
        Some(name) => fixture_type
            .dmx_modes
            .iter()
            .find(|m| {
                m.name
                    .as_deref()
                    .map(std::string::ToString::to_string)
                    .as_deref()
                    == Some(name)
            })
            .ok_or_else(|| anyhow::anyhow!("GDTF file has no DMX mode named {name:?}"))?,
        None => fixture_type
            .dmx_modes
            .first()
            .ok_or_else(|| anyhow::anyhow!("GDTF file's fixture type defines no DMX modes"))?,
    };

    // Which geometry attributes are Pan/Tilt, and which node's name each
    // one targets — read straight from this mode's own DMXChannel list
    // (`ch.geometry`, `logical_channels[0].attribute`), the real
    // manufacturer-declared association, not a guess.
    let mut pan_targets = Vec::new();
    let mut tilt_targets = Vec::new();
    for ch in &mode.dmx_channels {
        let Some(logical) = ch.logical_channels.first() else {
            continue;
        };
        let attr_name = logical.attribute.to_string();
        let geometry_name = ch.geometry.to_string();
        match attr_name.as_str() {
            "Pan" => pan_targets.push(geometry_name),
            "Tilt" => tilt_targets.push(geometry_name),
            _ => {}
        }
    }

    // The mode's own `Geometry` attribute names which top-level tree this
    // mode actually uses (a file can define more than one geometry tree —
    // see the spec's "More Complex Fixture Type" example); fall back to
    // the first declared tree if the mode doesn't say.
    let root_geometry = match &mode.geometry {
        Some(name) => fixture_type
            .geometries
            .iter()
            .find(|g| {
                g.name().map(std::string::ToString::to_string).as_deref()
                    == Some(name.to_string().as_str())
            })
            .ok_or_else(|| anyhow::anyhow!("DMX mode's start geometry {name:?} not found"))?,
        None => fixture_type
            .geometries
            .first()
            .ok_or_else(|| anyhow::anyhow!("fixture type defines no geometry trees"))?,
    };

    let mut models = ModelCache {
        resources,
        gdtf_file: path,
        loaded: HashMap::new(),
    };
    let root = build_node(
        root_geometry,
        fixture_type,
        &pan_targets,
        &tilt_targets,
        &mut models,
    );
    let fixture_type_name = fixture_type
        .name
        .as_deref()
        .unwrap_or(&fixture_type.short_name)
        .to_string();
    let dmx_mode_name = mode.name.as_deref().unwrap_or("").to_string();
    let (beam_angle_deg, field_angle_deg) = match first_beam_angles(root_geometry) {
        Some((beam, field)) => (Some(beam), field),
        None => (None, None),
    };
    Ok(GdtfFixture {
        fixture_type_name,
        dmx_mode_name,
        root,
        beam_angle_deg,
        field_angle_deg,
        photometry: first_beam_photometry(root_geometry),
    })
}

fn build_node(
    g: &Geometry,
    fixture_type: &gdtf::fixture_type::FixtureType,
    pan_targets: &[String],
    tilt_targets: &[String],
    models: &mut ModelCache<'_>,
) -> GdtfNode {
    let name = g.name().map(GdtfName::to_string).unwrap_or_default();
    let (local_pos, local_rot) = decompose_matrix(geometry_position(g));
    let shape = geometry_shape(g, fixture_type, models);
    let is_pan = pan_targets.iter().any(|t| t == &name);
    let is_tilt = tilt_targets.iter().any(|t| t == &name);
    let children = g
        .children()
        .iter()
        .map(|c| build_node(c, fixture_type, pan_targets, tilt_targets, models))
        .collect();
    GdtfNode {
        name,
        shape,
        local_pos,
        local_rot,
        is_pan,
        is_tilt,
        is_beam: matches!(g, Geometry::Beam(_)),
        children,
    }
}

/// `Geometry::position` isn't part of the `AnyGeometry` trait (each of
/// the ~18 concrete node types — Generic/Axis/Beam/Laser/Display/... —
/// carries it as its own field, not a shared one), so this has to match
/// every variant. All of them share the same `position: Matrix` field
/// shape in practice.
const fn geometry_position(g: &Geometry) -> Matrix {
    match g {
        Geometry::Generic(x) => x.position,
        Geometry::Axis(x) => x.position,
        Geometry::FilterBeam(x) => x.position,
        Geometry::FilterColor(x) => x.position,
        Geometry::FilterGobo(x) => x.position,
        Geometry::FilterShaper(x) => x.position,
        Geometry::Beam(x) => x.position,
        Geometry::MediaServerLayer(x) => x.position,
        Geometry::MediaServerCamera(x) => x.position,
        Geometry::MediaServerMaster(x) => x.position,
        Geometry::Display(x) => x.position,
        Geometry::Reference(x) => x.position,
        Geometry::Laser(x) => x.position,
        Geometry::WiringObject(x) => x.position,
        Geometry::Inventory(x) => x.position,
        Geometry::Structure(x) => x.position,
        Geometry::Support(x) => x.position,
        Geometry::Magnet(x) => x.position,
    }
}

/// What a `<Model>`'s file resolved to.
#[derive(Clone)]
enum ModelSource {
    /// A GLB the asset server will load: only its extent is known here.
    Gltf { lo: Vec3, hi: Vec3 },
    /// A 3DS, decoded on the spot.
    Raw(RawMesh),
}

/// The model files of one `.gdtf`, read at most once each: a file's
/// geometries routinely share a Model (every cell of a bar, both arms
/// of a yoke), and the zip is read through a seeking cursor, so this
/// keeps the read per distinct file rather than per node.
struct ModelCache<'a> {
    resources: &'a mut ResourceMap,
    /// The `.gdtf` itself, for the asset path a GLB is loaded by.
    gdtf_file: &'a Path,
    loaded: HashMap<String, Option<ModelSource>>,
}

impl ModelCache<'_> {
    // r[impl viz.gdtf-meshes] - a profile's own glb/3ds is what gets drawn
    fn get(&mut self, file: &str) -> Option<ModelSource> {
        if let Some(hit) = self.loaded.get(file) {
            return hit.clone();
        }
        let source = read_model_file(self.resources, file);
        self.loaded.insert(file.to_string(), source.clone());
        source
    }

    fn scene_path(&self, file: &str) -> String {
        crate::gdtf_assets::model_scene_path(self.gdtf_file, file).to_string()
    }
}

/// Reads `models/gltf/<file>.glb`, or failing that `models/3ds/<file>.3ds`
/// — the spec prefers glTF, and a file that ships both is meant to be
/// the same model twice. The GLB is only measured here (`glb_bounds`);
/// `bevy_gltf` loads it later. A missing or undecodable file is reported
/// and yields `None`, so the node falls back to a box of the declared
/// size rather than taking the fixture down with it.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "Vec3 subtraction is float, component-wise, and cannot panic or overflow"
)]
fn read_model_file(resources: &mut ResourceMap, file: &str) -> Option<ModelSource> {
    fn read(resources: &mut ResourceMap, file: &str, format: Model3Format) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        resources
            .read_model_mesh(file, format, Model3Detail::Default)
            .ok()?
            .read_to_end(&mut bytes)
            .ok()?;
        Some(bytes)
    }
    let mut last_err = None;
    if let Some(bytes) = read(resources, file, Model3Format::Gltf) {
        match glb_bounds(&bytes) {
            Ok(Some((lo, hi))) if (hi - lo).max_element() > 0.0 => {
                return Some(ModelSource::Gltf { lo, hi });
            }
            Ok(_) => last_err = Some(anyhow::anyhow!("Gltf model has no triangles")),
            Err(e) => last_err = Some(e),
        }
    }
    if let Some(bytes) = read(resources, file, Model3Format::Max3ds) {
        match parse_3ds(&bytes) {
            Ok(raw) if !raw.is_empty() => return Some(ModelSource::Raw(raw)),
            Ok(_) => last_err = Some(anyhow::anyhow!("Max3ds model has no triangles")),
            Err(e) => last_err = Some(e),
        }
    }
    match last_err {
        Some(e) => tracing::warn!(file = ?file, error = %e, "visualizer-3d: GDTF model unreadable; drawing a box"),
        None => tracing::warn!(file = ?file, "visualizer-3d: GDTF model has no glb or 3ds; drawing a box"),
    }
    None
}

/// The spec's own standard-primitive meshes (see
/// `assets/gdtf-primitives/LICENSE-NOTICE.txt`), decoded once per
/// process. Cube/Cylinder/Sphere/Pigtail have no file: they are made
/// procedurally in [`geometry_shape`].
// r[impl viz.gdtf-meshes] - the spec's standard primitives are real meshes too
fn standard_primitive(pt: PrimitiveType) -> Option<&'static RawMesh> {
    // layout:allow(static) the spec's primitive meshes, parsed once from the binary
    static MESHES: OnceLock<HashMap<PrimitiveType, RawMesh>> = OnceLock::new();
    let meshes = MESHES.get_or_init(|| {
        macro_rules! embed {
            ($($pt:ident => $file:literal),* $(,)?) => {{
                let mut m = HashMap::new();
                $(
                    match parse_3ds(include_bytes!(concat!(
                        "../assets/gdtf-primitives/", $file
                    ))) {
                        Ok(raw) if !raw.is_empty() => {
                            m.insert(PrimitiveType::$pt, raw);
                        }
                        Ok(_) => tracing::warn!(file = $file, "visualizer-3d: GDTF primitive is empty"),
                        Err(e) => tracing::warn!(file = $file, error = %e, "visualizer-3d: GDTF primitive unreadable"),
                    }
                )*
                m
            }};
        }
        embed! {
            Base => "primitivetype_base.3ds",
            Yoke => "primitivetype_yoke.3ds",
            Head => "primitivetype_head.3ds",
            Scanner => "primitivetype_scanner.3ds",
            Conventional => "primitivetype_conventional.3ds",
            Base1_1 => "primitivetype_base_1.1.3ds",
            Scanner1_1 => "primitivetype_scanner_1.1.3ds",
            Conventional1_1 => "primitivetype_conventional_1.1.3ds",
        }
    });
    meshes.get(&pt)
}

fn geometry_shape(
    g: &Geometry,
    fixture_type: &gdtf::fixture_type::FixtureType,
    models: &mut ModelCache<'_>,
) -> GdtfShape {
    // A <Beam> node is the light-exit point, not a physical housing —
    // never draw a primitive for it, regardless of whether it links a
    // Model (real files often do, for a lens/glass mesh): the emitter
    // spawned at its transform is what shows there.
    if matches!(g, Geometry::Beam(_)) {
        return GdtfShape::None;
    }
    let Some(model) = g.model(fixture_type) else {
        return GdtfShape::None;
    };
    // Spec, "3D Models": Length is the X extent, Width the Y extent,
    // Height the Z extent — GDTF is Z-up, the same as this project.
    let size = Vec3::new(
        f32_of_f64(model.length),
        f32_of_f64(model.width),
        f32_of_f64(model.height),
    );

    // A referenced model file wins over the primitive type: the spec lets
    // a profile set both, with the primitive as the fallback for readers
    // that can't decode the file.
    // (`File=""` is how most authoring tools write "no file".)
    let file = model.file.as_deref().filter(|f| !f.is_empty());
    if let Some(file) = file {
        match models.get(file) {
            Some(ModelSource::Gltf { lo, hi }) => {
                return GdtfShape::Gltf {
                    asset: models.scene_path(file),
                    lo,
                    hi,
                    scale: fit_scale_bounds(lo, hi, size),
                };
            }
            Some(ModelSource::Raw(raw)) => return GdtfShape::Mesh(raw_to_mesh(&raw, size)),
            None => {}
        }
    }

    match model.primitive_type {
        PrimitiveType::Cylinder => GdtfShape::Cylinder {
            height: size.z,
            radius: size.x * 0.5,
        },
        // A pigtail is the fixture's cable tail: a thin stub is all it
        // needs to be, and the spec ships no mesh for it.
        PrimitiveType::Pigtail => GdtfShape::Cylinder {
            height: size.z,
            radius: size.x.min(size.y) * 0.5,
        },
        PrimitiveType::Sphere => GdtfShape::Mesh(scaled_procedural(
            Sphere::new(0.5)
                .mesh()
                .ico(3)
                .unwrap_or_else(|_| Sphere::new(0.5).mesh().uv(16, 8)),
            size,
        )),
        PrimitiveType::Cube => GdtfShape::Box { size },
        PrimitiveType::Undefined if file.is_none() => GdtfShape::None,
        // Undefined-with-a-file that failed to decode, or a primitive
        // whose mesh didn't embed: a box of the declared size rather
        // than an invisible gap where the part should be.
        pt => standard_primitive(pt).map_or(GdtfShape::Box { size }, |raw| {
            GdtfShape::Mesh(raw_to_mesh(raw, size))
        }),
    }
}

/// A unit Bevy primitive, scaled so its bounds match `size`.
fn scaled_procedural(mesh: Mesh, size: Vec3) -> Mesh {
    mesh.scaled_by(size.max(Vec3::splat(0.005)))
}

/// Scale factors that fit `raw`'s bounds to `size`, per axis. An axis
/// the mesh has no extent on (a flat plate) or the model declares as
/// zero borrows the other axes' ratio, so a mesh authored in millimetres
/// against a metre-sized model still comes out the right size.
fn fit_scale(raw: &RawMesh, size: Vec3) -> Vec3 {
    let Some((lo, hi)) = raw.bounds() else {
        return Vec3::ONE;
    };
    fit_scale_bounds(lo, hi, size)
}

/// `fit_scale` on bounds already known — a GLB's, read from its header.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "Vec3 subtraction is float, component-wise, and cannot panic or overflow"
)]
fn fit_scale_bounds(lo: Vec3, hi: Vec3, size: Vec3) -> Vec3 {
    let extent = hi - lo;
    let ratio = |i: usize| -> Option<f32> {
        (extent[i] > 1e-6 && size[i] > 1e-6).then(|| size[i] / extent[i])
    };
    let fallback = (0..3).find_map(ratio).unwrap_or(1.0);
    Vec3::new(
        ratio(0).unwrap_or(fallback),
        ratio(1).unwrap_or(fallback),
        ratio(2).unwrap_or(fallback),
    )
}

/// Builds the Bevy mesh for a decoded model, scaled to the `<Model>`
/// dimensions about the origin.
///
/// The origin is the part's pivot — spec: "drawn around its own
/// suspension point" — so it is not recentred. A model without normals
/// is flat-shaded.
// r[impl viz.gdtf-meshes] - scaled to the Model's declared dimensions
#[must_use]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "Vec3 arithmetic here (scale, inverse-scale) is float, component-wise, and cannot panic or overflow"
)]
pub fn raw_to_mesh(raw: &RawMesh, size: Vec3) -> Mesh {
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology};

    let scale = fit_scale(raw, size);
    let positions: Vec<[f32; 3]> = raw
        .positions
        .iter()
        .map(|p| (Vec3::from(*p) * scale).to_array())
        .collect();
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_indices(Indices::U32(raw.indices.clone()));
    if raw.normals.len() == raw.positions.len() && !raw.normals.is_empty() {
        // Non-uniform scale bends normals: inverse-transpose of a
        // diagonal is 1/scale.
        let inv = Vec3::ONE / scale;
        let normals: Vec<[f32; 3]> = raw
            .normals
            .iter()
            .map(|n| (Vec3::from(*n) * inv).normalize_or_zero().to_array())
            .collect();
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    } else {
        mesh.duplicate_vertices();
        mesh.compute_flat_normals();
    }
    mesh
}

/// GDTF's `Matrix` is row-major with translation in column 3 of the first
/// three rows (confirmed against every real example in the spec's own
/// geometry.md — e.g. `{1,0,0,0}{0,1,0,0}{0,0,1,-0.225}{0,0,0,1}` is a
/// pure Z-translation, translation value as the last element of row 2).
fn decompose_matrix(m: Matrix) -> (Vec3, Quat) {
    let r = m.rows();
    let translation = Vec3::new(
        f32_of_f64(r[0][3]),
        f32_of_f64(r[1][3]),
        f32_of_f64(r[2][3]),
    );
    let col0 = Vec3::new(
        f32_of_f64(r[0][0]),
        f32_of_f64(r[1][0]),
        f32_of_f64(r[2][0]),
    );
    let col1 = Vec3::new(
        f32_of_f64(r[0][1]),
        f32_of_f64(r[1][1]),
        f32_of_f64(r[2][1]),
    );
    let col2 = Vec3::new(
        f32_of_f64(r[0][2]),
        f32_of_f64(r[1][2]),
        f32_of_f64(r[2][2]),
    );
    let rotation = Quat::from_mat3(&Mat3::from_cols(col0, col1, col2));
    (translation, rotation)
}

/// A directory of `.gdtf` files, keyed by the fixture-type name each one
/// declares, so a venue fixture can be matched to a real manufacturer
/// profile by its patch strings.
///
/// Loaded once at startup and shared: a rig has 71 fixtures and perhaps
/// four distinct types, so parsing per fixture would be re-reading the
/// same zip dozens of times.
#[derive(Default)]
pub struct GdtfLibrary {
    by_type: HashMap<String, GdtfFixture>,
    /// `aliases.json` next to the profiles: normalized venue model string
    /// -> normalized fixture-type name.
    aliases: HashMap<String, String>,
}

impl GdtfLibrary {
    /// Reads every `.gdtf` in `dir` and in each of its immediate
    /// subdirectories (`data/gdtf` holds downloaded manufacturer files,
    /// `data/gdtf/generated` the ones `tools/make_gdtf.py` writes), plus
    /// `dir/aliases.json` if present. A file that fails to parse is
    /// reported and skipped rather than failing the whole load — one bad
    /// download should not stop the visualizer opening.
    ///
    /// Two profiles with the same fixture-type name resolve
    /// deterministically: files are visited in sorted order, top level
    /// first, then each subdirectory, and a later file replaces an
    /// earlier one — so a generated profile in a subdirectory always wins
    /// over a downloaded one of the same name at the top level.
    ///
    /// # Errors
    ///
    /// If `dir` can't be read as a directory.
    pub fn load_dir(dir: &Path) -> anyhow::Result<Self> {
        let mut by_type = HashMap::new();
        let entries = std::fs::read_dir(dir)
            .map_err(|e| anyhow::anyhow!("reading {}: {e}", dir.display()))?;
        let mut files = Vec::new();
        let mut subdirs = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path.is_dir() {
                subdirs.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("gdtf") {
                files.push(path);
            }
        }
        files.sort();
        subdirs.sort();
        for sub in subdirs {
            let Ok(entries) = std::fs::read_dir(&sub) else {
                continue;
            };
            let mut nested: Vec<_> = entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("gdtf"))
                .collect();
            nested.sort();
            files.extend(nested);
        }
        for path in files {
            match import_geometry(&path, None) {
                Ok(fixture) => {
                    tracing::debug!(
                        fixture_type = %fixture.fixture_type_name,
                        mode = ?fixture.dmx_mode_name,
                        path = %path.display(),
                        "visualizer-3d: GDTF loaded"
                    );
                    by_type.insert(normalize(&fixture.fixture_type_name), fixture);
                }
                Err(e) => tracing::warn!(path = %path.display(), error = %e, "visualizer-3d: GDTF skipped"),
            }
        }
        let (aliases, display_scale) = load_aliases(&dir.join("aliases.json"));
        for (name, factor) in display_scale {
            if let Some(fixture) = by_type.get_mut(&name) {
                fixture.root.scale_by(factor);
            } else {
                tracing::warn!(name, "visualizer-3d: aliases.json _display_scale names no profile");
            }
        }
        Ok(Self { by_type, aliases })
    }

    /// The library from files in memory (a browser's, fetched from Drive):
    /// each `.gdtf` by the path it is addressed by and its bytes, held for
    /// the `gdtf://` source too, and `aliases.json`'s text. A file that
    /// doesn't parse is skipped, as [`GdtfLibrary::load_dir`] does; later
    /// files replace earlier ones of the same type.
    #[must_use]
    pub fn from_archives(files: Vec<(std::path::PathBuf, Vec<u8>)>, aliases: Option<&str>) -> Self {
        let mut by_type = HashMap::new();
        for (path, bytes) in files {
            let bytes: std::sync::Arc<[u8]> = bytes.into();
            match import_geometry_from(&path, std::io::Cursor::new(bytes.clone()), None) {
                Ok(fixture) => {
                    by_type.insert(normalize(&fixture.fixture_type_name), fixture);
                    crate::gdtf_assets::hold_archive(path, bytes);
                }
                Err(e) => tracing::warn!(path = %path.display(), error = %e, "visualizer-3d: GDTF skipped"),
            }
        }
        let (aliases, display_scale) = aliases
            .and_then(|text| {
                parse_aliases(text)
                    .inspect_err(|e| tracing::warn!(error = %e, "visualizer-3d: aliases ignored"))
                    .ok()
            })
            .unwrap_or_default();
        for (name, factor) in display_scale {
            if let Some(fixture) = by_type.get_mut(&name) {
                fixture.root.scale_by(factor);
            }
        }
        Self { by_type, aliases }
    }

    /// The workspace's own library: `data/gdtf` relative to the current
    /// directory (how `viz --venue data/venues/norco` addresses data), or
    /// failing that relative to the crate's own location, as the venue
    /// tests do. Returns an empty library, never an error, when neither
    /// exists — a checkout without profiles still gets placeholder
    /// meshes.
    #[must_use]
    pub fn load_default() -> Self {
        let Some(dir) = crate::paths::gdtf_dir() else {
            return Self::default();
        };
        Self::load_dir(&dir).unwrap_or_else(|e| {
            tracing::warn!(error = %e, dir = %dir.display(), "visualizer-3d: GDTF profiles did not load");
            Self::default()
        })
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_type.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.by_type.len()
    }

    /// Matches a patched fixture's manufacturer/model against the loaded
    /// profiles, in order:
    ///
    /// 1. the model string equals a fixture-type name (normalized —
    ///    generated profiles carry the console name verbatim);
    /// 2. `aliases.json` maps the model string to a fixture-type name;
    /// 3. a normalized substring in either direction, as a last resort —
    ///    Eos model strings carry DMX-mode suffixes and vary in
    ///    punctuation between channels of the same physical fixture, the
    ///    same leniency `fixture_profile::shape_for` uses.
    // r[impl viz.gdtf-aliases] - exact name, then aliases.json, then fuzzy
    #[must_use]
    pub fn find(&self, manufacturer: &str, model: &str) -> Option<&GdtfFixture> {
        let model_key = normalize(model);
        if let Some(fixture) = self.by_type.get(&model_key) {
            return Some(fixture);
        }
        if let Some(fixture) = self
            .aliases
            .get(&model_key)
            .and_then(|name| self.by_type.get(name))
        {
            return Some(fixture);
        }
        let needle = normalize(&format!("{manufacturer} {model}"));
        // Sorted so the fuzzy fallback is stable across runs, not
        // whichever HashMap bucket comes first.
        let mut keys: Vec<&String> = self.by_type.keys().collect();
        keys.sort();
        keys.into_iter().find_map(|key| {
            let hit = needle.contains(key.as_str())
                || key.contains(&model_key)
                || (!model_key.is_empty() && model_key.contains(key.as_str()));
            hit.then(|| self.by_type.get(key)).flatten()
        })
    }
}

/// `{"<venue model string>": "<fixture type name>"}`, both sides
/// normalized on load. Missing file: no aliases. Malformed file: reported
/// and treated as none.
/// Also reads `"_display_scale": {"<fixture type name>": factor}` —
/// profiles a venue wants drawn larger than life (a mini mover that
/// reads as a toy at true size from the back of the room). Applied to
/// the imported tree, never to the profile's own dimensions.
// r[impl viz.gdtf-aliases] - the alias file, and the display scales beside it
fn load_aliases(path: &Path) -> (HashMap<String, String>, HashMap<String, f32>) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (HashMap::new(), HashMap::new());
    };
    parse_aliases(&text).unwrap_or_else(|e| {
        tracing::warn!(path = %path.display(), error = %e, "visualizer-3d: aliases ignored");
        (HashMap::new(), HashMap::new())
    })
}

#[allow(clippy::type_complexity)]
fn parse_aliases(text: &str) -> anyhow::Result<(HashMap<String, String>, HashMap<String, f32>)> {
    let value: serde_json::Value = serde_json::from_str(text)?;
    let Some(map) = value.as_object() else {
        anyhow::bail!("aliases.json is not an object");
    };
    let mut aliases = HashMap::new();
    let mut scales = HashMap::new();
    for (k, v) in map {
        if k == "_display_scale" {
            let Some(entries) = v.as_object() else {
                anyhow::bail!("_display_scale is not an object");
            };
            for (name, factor) in entries {
                let Some(factor) = factor.as_f64() else {
                    anyhow::bail!("_display_scale {name:?} is not a number");
                };
                if factor <= 0.0 {
                    anyhow::bail!("_display_scale {name:?} must be positive");
                }
                scales.insert(normalize(name), f32_of_f64(factor));
            }
        } else if k.starts_with('_') {
            // Reserved for future metadata alongside `_display_scale`;
            // not itself an alias entry.
        } else if let Some(target) = v.as_str() {
            aliases.insert(normalize(k), normalize(target));
        } else {
            anyhow::bail!("alias {k:?} is not a string");
        }
    }
    Ok((aliases, scales))
}

/// Lowercased, with everything that is not alphanumeric removed — so
/// "Mac Aura XB", "mac-aura-xb" and "`MAC_AuraXB`" all compare equal.
fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Spawns `fixture`'s real Geometry tree as an entity hierarchy under
/// `parent`, and returns the entities that emit light.
///
/// A GDTF Geometry tree *is* a transform hierarchy — Base carries Yoke
/// carries Head carries Beam, each with its own local placement — so it
/// maps onto parent/child entities directly, and the kinematic chain
/// comes free: rotating the Yoke entity moves the head, the beam and
/// everything under them, because Bevy already propagates transforms.
/// The pre-Bevy version of this walked the tree every frame recomposing
/// world matrices by hand to bake triangles.
///
/// Joints are marked with `PanJoint`/`TiltJoint` from the file's own
/// `<DMXChannel>` `Geometry` associations, so a live reading rotates the
/// node the manufacturer says it rotates — not a guessed split point the
/// way the QLC+ placeholder mesh needs.
///
/// `nodes` receives every node's entity in pre-order — the order
/// `GdtfNode::bar_cells` counts in — so a caller can hang something under
/// a particular node of the file's tree after the fact.
/// Mesh assets shared across every fixture of a type.
///
/// A profile's tree is one `GdtfNode` per model, and every fixture of
/// that type is spawned from the same tree — so the mesh a node carries
/// is the same mesh for all forty-eight pars, and adding it to
/// `Assets<Mesh>` once per fixture made forty-eight GPU copies that the
/// engine could not batch. Keyed on the node's own address (the library
/// outlives the spawn) and the split, so the same model split the same
/// way is one asset and one instanced draw.
// r[impl viz.performance-budget] - one mesh asset per fixture model
pub struct SharedMeshes<'a> {
    pub assets: &'a mut Assets<Mesh>,
    cache: HashMap<(usize, u64), Handle<Mesh>>,
}

impl<'a> SharedMeshes<'a> {
    pub fn new(assets: &'a mut Assets<Mesh>) -> Self {
        Self {
            assets,
            cache: HashMap::new(),
        }
    }

    /// The handle for `key`, building the mesh with `build` only the
    /// first time it is asked for.
    pub fn get_or_add(&mut self, key: (usize, u64), build: impl FnOnce() -> Mesh) -> Handle<Mesh> {
        if let Some(handle) = self.cache.get(&key) {
            return handle.clone();
        }
        let handle = self.assets.add(build());
        self.cache.insert(key, handle.clone());
        handle
    }

    /// How many distinct meshes have been shared so far.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cache.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }
}

/// Size of the placeholder box for a GLB part that hasn't loaded yet: the
/// file's measured extent, fit to the `<Model>` dimensions — the same
/// `lo * scale..hi * scale` span `GdtfShape::Gltf`'s own doc comment
/// promises.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "Vec3 subtraction/multiplication is float, component-wise, and cannot panic or overflow"
)]
fn gltf_placeholder_size(lo: Vec3, hi: Vec3, scale: Vec3) -> Vec3 {
    (hi - lo) * scale
}

///
/// `assets` is what a GLB part is loaded through (`gdtf_assets`); with
/// `None` (a headless test with no asset server) such a part keeps its
/// placeholder box.
#[allow(clippy::too_many_arguments)]
pub fn spawn_gdtf_tree(
    commands: &mut Commands,
    parent: Entity,
    node: &GdtfNode,
    meshes: &mut SharedMeshes<'_>,
    material: &Handle<StandardMaterial>,
    assets: Option<&AssetServer>,
    emitters: &mut Vec<Entity>,
    nodes: &mut Vec<Entity>,
) {
    let mut entity = commands.spawn((
        Transform {
            translation: node.local_pos,
            rotation: node.local_rot,
            scale: Vec3::ONE,
        },
        Visibility::default(),
        Name::new(node.name.clone()),
        ChildOf(parent),
    ));
    if node.is_pan {
        entity.insert(PanJoint { rest: node.local_rot });
    }
    if node.is_tilt {
        entity.insert(TiltJoint { rest: node.local_rot });
    }
    let id = entity.id();
    nodes.push(id);

    match node.shape {
        GdtfShape::Box { size } => {
            let key = (std::ptr::from_ref::<GdtfNode>(node).addr(), 0);
            commands.spawn((
                Mesh3d(meshes.get_or_add(key, || {
                    Cuboid::from_size(size.max(Vec3::splat(0.005))).into()
                })),
                MeshMaterial3d(material.clone()),
                Transform::default(),
                ChildOf(id),
            ));
        }
        GdtfShape::Cylinder { height, radius } => {
            // Bevy's cylinder stands on +Y; this project's world and
            // GDTF's own geometry are Z-up, so it is laid over.
            let key = (std::ptr::from_ref::<GdtfNode>(node).addr(), 0);
            commands.spawn((
                Mesh3d(meshes.get_or_add(key, || {
                    Cylinder::new(radius.max(0.005), height.max(0.005)).into()
                })),
                MeshMaterial3d(material.clone()),
                Transform::from_rotation(Quat::from_rotation_arc(Vec3::Y, Vec3::Z)),
                ChildOf(id),
            ));
        }
        // Already in the node's Z-up frame and at the model's size: the
        // body material is the venue's, never the file's.
        GdtfShape::Mesh(ref mesh) => {
            let key = (std::ptr::from_ref::<GdtfNode>(node).addr(), 0);
            commands.spawn((
                Mesh3d(meshes.get_or_add(key, || mesh.clone())),
                MeshMaterial3d(material.clone()),
                Transform::default(),
                ChildOf(id),
            ));
        }
        // The file's own GLB: a box of the part's size now, the scene
        // — with the file's materials — when `bevy_gltf` has it.
        GdtfShape::Gltf {
            ref asset,
            lo,
            hi,
            scale,
        } => {
            let key = (std::ptr::from_ref::<GdtfNode>(node).addr(), 0);
            let placeholder = meshes.get_or_add(key, || {
                Cuboid::from_size(gltf_placeholder_size(lo, hi, scale).max(Vec3::splat(0.005)))
                    .into()
            });
            crate::gdtf_assets::spawn_model(
                commands,
                id,
                assets,
                asset,
                crate::gdtf_assets::Placeholder {
                    mesh: placeholder,
                    material,
                },
                crate::gdtf_assets::ModelFit { lo, hi, scale },
            );
        }
        // Nothing to draw — a `<Beam>` node, or a socket/inlet with no
        // model. Only the former is a light source, decided below.
        GdtfShape::None => {}
    }
    // A `<Beam>` node is the light-exit point, not a housing: nothing is
    // drawn for it, but its transform is exactly where a beam starts and
    // which way it points, which is what the caller wants back. A file
    // may declare more than one (a multi-lens fixture). Every model-less
    // `<Geometry>` used to be pushed here too, which put four emitters on
    // a par's DMX/power sockets — up at the pigtail, above the head —
    // and lit the room from there instead of from the lens.
    // r[impl viz.emitter-at-beam-node] - only a <Beam> node emits
    if node.is_beam {
        emitters.push(id);
    }

    for child in &node.children {
        spawn_gdtf_tree(
            commands, id, child, meshes, material, assets, emitters, nodes,
        );
    }
}

/// The node a live Pan reading rotates, per the fixture's own file: from
/// its own rotation in the file (`rest`), which a reading turns, never
/// replaces.
#[derive(Component)]
pub struct PanJoint {
    pub rest: Quat,
}

/// The node a live Tilt reading rotates, per the fixture's own file, from
/// its `rest` as [`PanJoint`].
#[derive(Component)]
pub struct TiltJoint {
    pub rest: Quat,
}

