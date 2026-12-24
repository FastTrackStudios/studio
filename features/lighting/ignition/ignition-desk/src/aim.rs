//! Where the desk's lights point and reach: the rig's points, the groups
//! that light them, the front layer a focus lays over a look, a hit's
//! groups, the talking light.

use std::collections::BTreeMap;

use launcher_model::busk::{Busk, Focus};
use launcher_model::desk::{DeskPress, PhoneDesk, StagePoint};

/// A fixed fixture's beam, half its angle, degrees, for which fixtures
/// light a lead point (the fixture library doesn't say a beam's spread).
const BEAM_HALF_ANGLE: f32 = 25.0;

/// The rig's groups for each profile role it binds.
#[must_use]
pub fn role_bindings(patch: &patch::Patch) -> BTreeMap<String, Vec<String>> {
    fn groups(selection: &patch::Selection) -> Vec<String> {
        match selection {
            patch::Selection::Group(name) => vec![name.clone()],
            patch::Selection::Union(all) => all.iter().flat_map(groups).collect(),
            _ => Vec::new(),
        }
    }
    patch
        .bindings()
        .roles
        .iter()
        .map(|(role, selection)| (role.clone(), groups(selection)))
        .filter(|(_, g)| !g.is_empty())
        .collect()
}

/// The rig's focus points (position palettes that are a point in the
/// room): name and where.
pub(crate) fn focus_points(palettes: &palette::Palettes) -> Vec<(String, patch::Vec3)> {
    palettes
        .palettes
        .iter()
        .filter_map(|p| match &p.body {
            palette::Body::Position(palette::Position::FocusPoint { x, y, z }) => {
                Some((p.name.clone(), patch::Vec3 { x: *x, y: *y, z: *z }))
            }
            _ => None,
        })
        .collect()
}

/// The position entries that aim at one of `points`, each name once.
pub(crate) fn stage_points(desk: &playback::Desk, points: &[(String, patch::Vec3)]) -> Vec<StagePoint> {
    let mut out: Vec<StagePoint> = Vec::new();
    for entry in desk.columns.iter().flat_map(|column| &column.entries) {
        let playback::Content::Palette { palette } = &entry.content else {
            continue;
        };
        if palette.kind != palette::PaletteKind::Position || out.iter().any(|each| each.name == entry.name) {
            continue;
        }
        if let Some((_, at)) = points.iter().find(|(name, _)| *name == palette.name) {
            out.push(StagePoint {
                name: entry.name.clone(),
                across: at.x as f32,
                down: at.y as f32,
            });
        }
    }
    out
}

/// The desk's groups whose placed fixtures, at rest, mostly light one of
/// `leads` (the front lights covering the lead).
#[must_use]
pub fn lead_groups(patch: &patch::Patch, palettes: &palette::Palettes, desk: &PhoneDesk, leads: &[String]) -> Vec<usize> {
    let points: Vec<patch::Vec3> = focus_points(palettes)
        .into_iter()
        .filter(|(name, _)| leads.contains(name))
        .map(|(_, at)| at)
        .collect();
    if points.is_empty() {
        return Vec::new();
    }
    let groups = patch.groups();
    (0..desk.groups.len())
        .filter(|n| {
            let Some(group) = groups.iter().find(|g| g.name == desk.groups[*n].name) else {
                return false;
            };
            let placed: Vec<(u32, patch::Vec3, patch::Quat, f32)> = group
                .chans
                .iter()
                .filter_map(|chan| {
                    patch
                        .get(*chan)
                        .and_then(|p| p.placement.as_ref().map(|at| (*chan, at.position, at.orientation, BEAM_HALF_ANGLE)))
                })
                .collect();
            let lit = points
                .iter()
                .map(|point| light_patch::focus::covering(&placed, *point).len())
                .max()
                .unwrap_or(0);
            !placed.is_empty() && lit * 2 >= placed.len()
        })
        .collect()
}

/// The front layer `focus` lays over look `look`, aimed at `leads`; empty
/// for a look with its own at this focus.
#[must_use]
pub fn aimed(
    patch: &patch::Patch,
    palettes: &palette::Palettes,
    desk: &PhoneDesk,
    look: &str,
    focus: f32,
    leads: &[String],
) -> Vec<DeskPress> {
    let own = desk
        .look_named(look)
        .is_some_and(|l| l.recorded.iter().any(|(_, f)| *f == Focus::nearest(focus)));
    if own {
        return Vec::new();
    }
    desk.focus_layer(focus, &lead_groups(patch, palettes, desk, leads))
        .into_iter()
        .chain(desk.lead_aim(leads))
        .collect()
}

/// Where and how hard a hit or a fill plays while one of Ignition's
/// library looks is on (docs/ignition/concepts.md, "Energy-relative
/// hits"): the groups of the roles it reaches at the energy and focus, and
/// the look's hit strength at the energy. None: another look (it plays on
/// every column, at full, as before).
#[must_use]
pub fn shaped(patch: &patch::Patch, busk: &Busk) -> Option<(Vec<String>, f32)> {
    use launcher_model::library_looks::{hit_groups, hit_roles, strength_at};
    let (_, look) = ignition_library::Library::shared().look_named(busk.look.as_deref()?)?;
    let groups = hit_groups(&crate::library_roles(patch), &hit_roles(busk.energy, Focus::nearest(busk.focus)));
    (!groups.is_empty()).then(|| (groups, strength_at(look, busk.energy)))
}

/// The talking light (docs/ignition/concepts.md, "Talking"): the library's
/// overlay through the venue's roles, its key on the key groups lighting
/// the talking point (the venue's point named for talking, else the
/// centre, else the lead); on, laid over the stage at its own level; off,
/// the columns it took given back.
#[must_use]
pub fn talking(patch: &patch::Patch, palettes: &palette::Palettes, desk: &PhoneDesk, leads: &[String], on: bool) -> Vec<DeskPress> {
    use launcher_model::talking::{layer, overlay, point, presses, released};
    let library = ignition_library::Library::shared();
    let Some(look) = overlay(library) else { return Vec::new() };
    let on_point: Vec<String> = point(&desk.points, leads)
        .map(|at| {
            lead_groups(patch, palettes, desk, &[at])
                .into_iter()
                .filter_map(|n| desk.groups.get(n).map(|g| g.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    let lit = layer(desk, look, &crate::library_roles(patch), &on_point);
    if on {
        presses(desk, &lit, library.presets.get(&look.default_preset))
    } else {
        released(desk, &lit)
    }
}
