//! The show's desk as Ignition's pages read it, and what their asks change
//! of it, as values: nothing here holds a desk or runs an action. The app
//! runs the edits as the engine's actions (apps/studio's `lights_busk`); a
//! page that lights its own stage applies them (`ignition-engine`).

mod aim;
pub mod edits;
mod phone;

use std::collections::BTreeMap;

pub use aim::{aimed, lead_groups, role_bindings, shaped, talking};
use launcher_model::busk::Focus;
use launcher_model::desk::{ColourPreset, PhoneDesk, presets_from};
use launcher_model::live_fx::FxKind;
use launcher_model::looks::{PhoneLook, Step};
pub use phone::desk_of;

#[must_use]
pub fn focus_of(focus: Focus) -> playback::Focus {
    match focus {
        Focus::Dark => playback::Focus::Dark,
        Focus::Silhouette => playback::Focus::Silhouette,
        Focus::Ambient => playback::Focus::Ambient,
        Focus::Lead => playback::Focus::Lead,
        Focus::All => playback::Focus::All,
    }
}

const fn focus_from(focus: playback::Focus) -> Focus {
    match focus {
        playback::Focus::Dark => Focus::Dark,
        playback::Focus::Silhouette => Focus::Silhouette,
        playback::Focus::Ambient => Focus::Ambient,
        playback::Focus::Lead => Focus::Lead,
        playback::Focus::All => Focus::All,
    }
}

#[must_use]
pub const fn kind_of(kind: FxKind) -> playback::FxKind {
    match kind {
        FxKind::Hit => playback::FxKind::Hit,
        FxKind::Build => playback::FxKind::Build,
        FxKind::Fill => playback::FxKind::Fill,
        FxKind::Stop => playback::FxKind::Stop,
        FxKind::Final => playback::FxKind::Final,
        FxKind::Swell => playback::FxKind::Swell,
    }
}

fn kind_back(kind: playback::FxKind) -> Option<FxKind> {
    FxKind::ALL.into_iter().find(|each| kind_of(*each) == kind)
}

/// `out`'s live parts from `desk`, the rig's `palettes` and the effect
/// library's `effects` (each with its tags): the looks, the tags, the
/// colours and presets, the stage's points. Its columns are [`desk_of`]'s.
pub fn fill(out: &mut PhoneDesk, desk: &playback::Desk, palettes: &palette::Palettes, effects: Vec<(String, Vec<String>)>) {
    out.levels = desk.energy_levels();
    out.looks = desk
        .looks
        .iter()
        .map(|look| PhoneLook {
            id: look.id.0,
            name: look.name.clone(),
            steps: desk
                .look_steps(look)
                .into_iter()
                .map(|step| Step {
                    id: step.id,
                    name: step.name,
                    at: step.at,
                })
                .collect(),
            recorded: look.cells.iter().map(|cell| (cell.energy, focus_from(cell.focus))).collect(),
            fx: look
                .fx
                .iter()
                .filter_map(|o| Some((kind_back(o.kind)?, o.include.clone(), o.exclude.clone())))
                .collect(),
        })
        .collect();
    out.live_fx = FxKind::ALL.iter().map(|kind| (*kind, desk.fx_palette(kind_of(*kind)))).collect();
    out.library = effects
        .into_iter()
        .map(|(name, tags)| {
            let own = desk.tags_of_effect(&name);
            let tags = if own.is_empty() { tags } else { own.to_vec() };
            (name, tags)
        })
        .collect();
    out.colours = palettes
        .palettes
        .iter()
        .filter_map(|p| match &p.body {
            palette::Body::Colour(colour) => Some((p.name.clone(), phone::css(colour))),
            _ => None,
        })
        .collect();
    let swatch = |name: &String| {
        let css = out.colours.iter().find(|(n, _)| n == name).map(|(_, css)| css.clone());
        (name.clone(), css.unwrap_or_else(|| "#26262c".to_owned()))
    };
    out.own_presets = !desk.presets.is_empty();
    out.presets = if desk.presets.is_empty() {
        presets_from(&out.colours)
    } else {
        desk.presets
            .iter()
            .map(|p| ColourPreset {
                name: p.name.clone(),
                colours: p.colours.iter().map(swatch).collect(),
            })
            .collect()
    };
    let points = aim::focus_points(palettes);
    out.stage = aim::stage_points(desk, &points);
    out.points = points.into_iter().map(|(name, _)| name).collect();
    out.library_looks = launcher_model::library_looks::listed(ignition_library::Library::shared());
    out.plan.clone_from(&desk.plan);
    out.cues.clone_from(&desk.cues);
}

/// The library's roles, each with the rig's groups that play it.
#[must_use]
pub fn library_roles(patch: &patch::Patch) -> BTreeMap<String, Vec<String>> {
    launcher_model::library_looks::role_groups(ignition_library::Library::shared(), &role_bindings(patch))
}

#[cfg(test)]
mod tests;
