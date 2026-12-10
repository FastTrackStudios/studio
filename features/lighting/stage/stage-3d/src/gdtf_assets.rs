//! The `gdtf://` asset source: Bevy's own glTF loader, fed straight from
//! the model files inside a `.gdtf` zip.
//!
//! A `.gdtf` is a zip, and a profile's 3D model is an entry in it
//! (`models/gltf/<file>.glb`). Rather than decoding that GLB by hand —
//! which `gdtf_mesh.rs` used to do, and which dropped the file's
//! materials, tangents and node hierarchy on the floor — the zip is
//! exposed to the asset server as a source of its own, so a model is
//! addressed as
//!
//! ```text
//! gdtf://abs/path/to/Manufacturer@Fixture@Rev.gdtf/models/gltf/Body.glb#Scene0
//! ```
//!
//! and `bevy_gltf` loads it like any other scene. The importer
//! (`gdtf_geometry.rs`) keeps working synchronously on the file's
//! header — the model's extent comes from the accessor bounds glTF
//! requires — so a fixture spawns at once with a box the size of its
//! `<Model>` where the mesh will be, and [`swap_in_loaded_models`]
//! removes the box the moment the scene has spawned. The emitter is a
//! child of the `<Beam>` node, never of the drawn body, so nothing
//! about the swap touches it (`viz.one-emitter-tree`).
//!
//! `GdtfSourcePlugin` has to be added **before** `DefaultPlugins`: an
//! asset source can only be registered before `AssetPlugin` builds the
//! server. `GdtfAssetsPlugin` (the swap system) goes anywhere after.

use crate::spawn::{Fixture, FixtureBody, PartMaterial};
use bevy::asset::CowArc;
use bevy::asset::io::AssetSourceBuilder;
use bevy::asset::io::{AssetReader, AssetReaderError, PathStream, Reader, VecReader};
use bevy::asset::{AssetApp, AssetPath};
use bevy::gltf::GltfAssetLabel;
use bevy::picking::Pickable;
use bevy::prelude::*;
use bevy::world_serialization::{WorldAssetRoot, WorldInstance};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The asset source id: the scheme before `://`.
pub const SOURCE: &str = "gdtf";

/// The rotation that takes a glTF scene (Y-up) into GDTF's frame
/// (Z-up): `(x, y, z) -> (x, -z, y)`, a quarter turn about X. The same
/// map `gdtf_mesh::y_up_to_z_up` applies to the file's bounds.
#[must_use]
pub fn gltf_to_gdtf() -> Quat {
    Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)
}

/// The asset path of `models/gltf/<file>.glb` inside `gdtf_file`, as the
/// scene the loader spawns.
///
/// `gdtf_file` is made absolute, so the path means the same thing whatever
/// the process's working directory is when the load finally runs.
///
/// The archive's absolute path is carried **without its root** (`run/
/// media/.../x.gdtf`, not `/run/media/...`): the asset server refuses a
/// rooted path as one that escapes the assets folder, which is the
/// right rule for a path read out of a scene file and beside the point
/// for a source whose every path is one of the profile library's own.
/// [`GdtfZipReader::split`] puts the root back.
#[must_use]
pub fn model_scene_path(gdtf_file: &Path, file: &str) -> AssetPath<'static> {
    let abs = std::fs::canonicalize(gdtf_file).unwrap_or_else(|_| gdtf_file.to_path_buf());
    let rootless: PathBuf = abs
        .components()
        .filter(|c| !matches!(c, std::path::Component::RootDir))
        .collect();
    GltfAssetLabel::Scene(0).from_asset(format!(
        "{SOURCE}://{}/models/gltf/{file}.glb",
        rootless.to_string_lossy()
    ))
}

/// Serves zip entries: the path's `<something>.gdtf` prefix is the
/// archive, the rest the entry inside it.
pub struct GdtfZipReader;

impl GdtfZipReader {
    /// `a/b/x.gdtf/models/gltf/Body.glb` -> (`/a/b/x.gdtf`, `models/gltf/Body.glb`)
    /// — the archive path is absolute again (see [`model_scene_path`]).
    #[must_use]
    pub fn split(path: &Path) -> Option<(PathBuf, String)> {
        let mut archive = PathBuf::from("/");
        let mut components = path.components();
        while let Some(c) = components.next() {
            archive.push(c);
            if archive.extension().and_then(|e| e.to_str()) == Some("gdtf") {
                let entry: PathBuf = components.collect();
                let entry = entry.to_string_lossy().replace('\\', "/");
                return (!entry.is_empty()).then_some((archive, entry));
            }
        }
        None
    }

    /// Reads one entry of one archive into memory. Synchronous: a model
    /// is a few hundred kilobytes and the asset server already runs its
    /// loaders on the IO task pool.
    ///
    /// # Errors
    ///
    /// If `path` doesn't name a `gdtf://`-shaped entry, the archive can't
    /// be opened, or the named entry isn't in it.
    pub fn read_entry(path: &Path) -> Result<Vec<u8>, AssetReaderError> {
        let Some((archive, entry)) = Self::split(path) else {
            return Err(AssetReaderError::NotFound(path.to_path_buf()));
        };
        let io = |e: std::io::Error| AssetReaderError::Io(std::sync::Arc::new(e));
        if let Some(bytes) = held(&archive) {
            return read_from(std::io::Cursor::new(bytes), &archive, &entry, path);
        }
        let file = std::fs::File::open(&archive).map_err(io)?;
        read_from(file, &archive, &entry, path)
    }
}

/// Archives held in memory (a browser's, fetched), by the absolute path
/// their models are addressed by; looked up before the disk.
fn archives() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, std::sync::Arc<[u8]>>> {
    // layout:allow(static) Bevy makes the asset reader from its plugin with no handle to pass; the page's fetched GDTF archives are held here for it
    static HELD: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, std::sync::Arc<[u8]>>>> = std::sync::OnceLock::new();
    HELD.get_or_init(std::sync::Mutex::default)
}

/// Holds `bytes` as the archive at `path` (absolute: `/gdtf/x.gdtf`), so
/// `gdtf://` serves its models with no file on disk.
pub fn hold_archive(path: PathBuf, bytes: std::sync::Arc<[u8]>) {
    let path = if path.is_absolute() { path } else { Path::new("/").join(path) };
    archives().lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(path, bytes);
}

fn held(archive: &Path) -> Option<std::sync::Arc<[u8]>> {
    archives().lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(archive).cloned()
}

/// One entry of an open archive, read whole.
fn read_from<R: std::io::Read + std::io::Seek>(file: R, archive: &Path, entry: &str, path: &Path) -> Result<Vec<u8>, AssetReaderError> {
    let io = |e: std::io::Error| AssetReaderError::Io(std::sync::Arc::new(e));
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| io(std::io::Error::other(format!("{}: {e}", archive.display()))))?;
    let mut item = match zip.by_name(entry) {
        Ok(item) => item,
        Err(zip::result::ZipError::FileNotFound) => {
            return Err(AssetReaderError::NotFound(path.to_path_buf()));
        }
        Err(e) => return Err(io(std::io::Error::other(format!("{entry}: {e}")))),
    };
    // Widening a size hint: on a 32-bit target a zip entry could in
    // principle overflow `usize`, but this is only a `with_capacity`
    // hint, so falling back to no pre-reservation rather than an
    // audited-but-wrong cast is the safe answer — `read_to_end` below
    // still grows the buffer to fit whatever the entry actually is.
    let mut bytes = Vec::with_capacity(usize::try_from(item.size()).unwrap_or(0));
    item.read_to_end(&mut bytes).map_err(io)?;
    Ok(bytes)
}

impl AssetReader for GdtfZipReader {
    async fn read<'a>(
        &'a self,
        path: CowArc<'a, Path>,
    ) -> Result<impl Reader + 'a, AssetReaderError> {
        Self::read_entry(&path).map(VecReader::new)
    }

    /// A zip carries no `.meta` sidecars; the loader's defaults apply.
    async fn read_meta<'a>(
        &'a self,
        path: CowArc<'a, Path>,
    ) -> Result<impl Reader + 'a, AssetReaderError> {
        Err::<VecReader, _>(AssetReaderError::NotFound(path.to_path_buf()))
    }

    async fn read_directory<'a>(
        &'a self,
        path: &'a Path,
    ) -> Result<Box<PathStream>, AssetReaderError> {
        Err(AssetReaderError::NotFound(path.to_path_buf()))
    }

    async fn is_directory<'a>(&'a self, _path: &'a Path) -> Result<bool, AssetReaderError> {
        Ok(false)
    }
}

/// Registers the `gdtf://` source. Add before `DefaultPlugins`.
pub struct GdtfSourcePlugin;

impl Plugin for GdtfSourcePlugin {
    fn build(&self, app: &mut App) {
        app.register_asset_source(SOURCE, AssetSourceBuilder::new(|| Box::new(GdtfZipReader)));
    }
}

/// The box drawn where a GLB model will be until its scene has spawned.
#[derive(Component)]
pub struct GltfPlaceholder;

/// The `WorldAssetRoot` entity of a fixture part loaded from its
/// profile's GLB, and the placeholder it replaces.
#[derive(Component)]
pub struct GltfBody {
    pub placeholder: Entity,
}

/// Removes each placeholder once its scene is in the world. A load that
/// fails leaves the box where the part is — a fixture with a wrong-sized
/// box in it is a better fault report than a gap.
// r[impl viz.gdtf-meshes] - the placeholder gives way to the loaded scene
pub fn swap_in_loaded_models(
    mut commands: Commands,
    bodies: Query<(Entity, &GltfBody), Added<WorldInstance>>,
) {
    for (scene, body) in &bodies {
        if let Ok(mut placeholder) = commands.get_entity(body.placeholder) {
            placeholder.despawn();
        }
        commands.entity(scene).remove::<GltfBody>();
    }
}

/// Gives each fixture its own copy of the materials its GLB parts came
/// with, and makes those parts pickable.
///
/// `bevy_gltf` hands every instance of a file the same material
/// handles, so all forty-eight pars of one type drew with one
/// `StandardMaterial`. Nothing on the fixture pointed at it, so the
/// hover and selection tints (`picking::tint_bodies`) never reached a
/// par; and had they, every par would have lit up together. Here each
/// mesh that lands under a fixture with a material the fixture does not
/// own gets a per-fixture clone — one per distinct source material, so
/// three meshes sharing one material share one clone — recorded on the
/// [`FixtureBody`] so the glow and the tints treat it like the body.
///
/// Runs on `Added<MeshMaterial3d>` rather than on the scene root so it
/// is indifferent to which frame the scene's children appear in; the
/// clone's own insertion trips `Added` again a frame later and is
/// recognised as already owned.
// r[impl studio.program.pick-and-gizmos] - a GLB fixture tints through its own materials
pub fn adopt_scene_materials(
    mut commands: Commands,
    fresh: Query<
        (Entity, &MeshMaterial3d<StandardMaterial>),
        (
            Added<MeshMaterial3d<StandardMaterial>>,
            Without<Fixture>,
            // A lens is lit by its emitter, not a body part to adopt.
            Without<crate::spawn::LensGlass>,
        ),
    >,
    parents: Query<&ChildOf>,
    roots: Query<(), With<FixtureBody>>,
    mut bodies: Query<&mut FixtureBody>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (mesh, MeshMaterial3d(handle)) in &fresh {
        let Some(root) = parents.iter_ancestors(mesh).find(|&e| roots.get(e).is_ok()) else {
            continue;
        };
        let Ok(mut body) = bodies.get_mut(root) else {
            continue;
        };
        // The scene's meshes are what the ray hits; the root's observers
        // hear about it by bubbling. The marker is what keeps that true
        // if picking is ever made opt-in.
        commands.entity(mesh).insert(Pickable::default());
        if body.owns(handle) {
            continue;
        }
        let clone = if let Some(part) = body.parts.iter().find(|p| p.source == handle.id()) {
            part.material.clone()
        } else {
            let Some(source) = materials.get(handle).cloned() else {
                continue;
            };
            let base_emissive = source.emissive;
            let clone = materials.add(source);
            body.parts.push(PartMaterial {
                source: handle.id(),
                material: clone.clone(),
                base_emissive,
            });
            clone
        };
        commands.entity(mesh).insert(MeshMaterial3d(clone));
    }
}

/// The swap and the material adoption. Goes with `VizPlugin`.
pub struct GdtfAssetsPlugin;

impl Plugin for GdtfAssetsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                swap_in_loaded_models,
                adopt_scene_materials.before(crate::spawn::update_fixture_bodies),
            ),
        );
    }
}

/// The three numbers the importer reads off a `<Geometry>` and hands
/// straight back: `lo..hi` is the model's unscaled extent in GDTF's frame,
/// `scale` the per-axis fit to the `<Model>` dimensions.
///
/// They travel together because they are only ever meaningful together.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelFit {
    pub lo: Vec3,
    pub hi: Vec3,
    pub scale: Vec3,
}

/// What stands in for a model until its GLB lands — a box of the right
/// size in the rig's default skin.
pub struct Placeholder<'a> {
    pub mesh: Handle<Mesh>,
    pub material: &'a Handle<StandardMaterial>,
}

/// Spawns a GLB model under `parent`: the placeholder now, the scene
/// when it lands. Without an `AssetServer` (a headless test with no
/// asset plugin) only the placeholder is spawned.
pub fn spawn_model(
    commands: &mut Commands,
    parent: Entity,
    assets: Option<&AssetServer>,
    asset: &str,
    placeholder: Placeholder<'_>,
    fit: ModelFit,
) {
    let ModelFit { lo, hi, scale } = fit;
    // `Vec3`'s `Add`/`Mul` are float, component-wise, and cannot panic or
    // overflow — `arithmetic_side_effects` fires on any operator-
    // overloaded type, not just the primitive integers the lint is
    // really about (see docs/ops/clippy.md and
    // `gdtf_mesh.rs::walk_bounds`'s identical suppression).
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "Vec3 arithmetic is float, component-wise, and cannot panic or overflow"
    )]
    let centre = (lo + hi) * 0.5 * scale;
    let placeholder = commands
        .spawn((
            GltfPlaceholder,
            Mesh3d(placeholder.mesh),
            MeshMaterial3d(placeholder.material.clone()),
            Transform::from_translation(centre),
            ChildOf(parent),
        ))
        .id();
    let Some(assets) = assets else {
        return;
    };
    // The scene is Y-up and in the file's own units. Bevy composes a
    // `Transform` as translate * rotate * scale, so the scale below is
    // applied in the *file's* frame before the rotation stands it up:
    // the fit computed on Z-up axes (x, y, z) is therefore fed back as
    // (x, z, y) — the file's Z becomes GDTF's Y and vice versa.
    commands.spawn((
        WorldAssetRoot(assets.load(AssetPath::parse(asset).clone_owned())),
        GltfBody { placeholder },
        Transform {
            translation: Vec3::ZERO,
            rotation: gltf_to_gdtf(),
            scale: Vec3::new(scale.x, scale.z, scale.y),
        },
        Visibility::default(),
        Name::new("gltf"),
        ChildOf(parent),
    ));
}


