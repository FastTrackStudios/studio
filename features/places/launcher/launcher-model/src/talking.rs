//! Talking (docs/ignition/concepts.md, "Talking"): a backup lit talking
//! position, a toggle of its own on the main page. On, the library's
//! overlay (House / Talking: a white key on the talking point, the
//! audience and the house up) is laid over whatever plays at its own
//! level, whatever the Energy fader (even at 0, dark) and the focus are.
//! It is neither a focus nor an energy step.
//!
//! Pure: the app hands in the desk, which groups play each role and which
//! groups light the talking point; the answers are desk presses.

use std::collections::BTreeMap;

use ignition_library::{Library, Look};

use crate::desk::{DeskParam, DeskPress, Family, PhoneDesk};
use crate::library_looks::{colour_entry, level_entry, step_level};

/// The overlay the Talking toggle lays over the stage: the library's
/// `house-talking`, else its first overlay.
#[must_use]
pub fn overlay(library: &Library) -> Option<&Look> {
    library
        .looks
        .get("house-talking")
        .filter(|look| look.kind == "overlay")
        .or_else(|| library.looks.values().find(|look| look.kind == "overlay"))
}

/// The venue's stage point the talking light is on: one named for talking,
/// else the centre, else the first lead point.
#[must_use]
pub fn point(points: &[String], leads: &[String]) -> Option<String> {
    let named = |words: &[&str]| points.iter().find(|p| words.iter().any(|w| p.to_lowercase().contains(w))).cloned();
    named(&["talk"])
        .or_else(|| named(&["centre", "center"]))
        .or_else(|| leads.first().cloned())
}

/// One group the talking light reaches: its level and the preset slot its
/// colour comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct Lit {
    pub group: String,
    pub level: f32,
    pub slot: String,
}

/// The groups `overlay` lights and how: each role of its step through the
/// venue's `roles`, at the step's level times the overlay's own. The key
/// is the key groups lighting the talking point (`on_point`, the groups
/// whose fixtures cover it), else every key group; with no key role, the
/// desk's front groups. A group two roles share takes the higher level.
#[must_use]
pub fn layer(desk: &PhoneDesk, overlay: &Look, roles: &BTreeMap<String, Vec<String>>, on_point: &[String]) -> Vec<Lit> {
    let Some(step) = overlay.steps.first() else { return Vec::new() };
    let own = overlay.level.unwrap_or(1.0).clamp(0.0, 1.0);
    let front: Vec<String> = desk.front_and_back().0.into_iter().map(|n| desk.groups[n].name.clone()).collect();
    let mut out: Vec<Lit> = Vec::new();
    for role in step.levels.keys() {
        let level = step_level(overlay, step, role) * own;
        let slot = overlay.colour_slots.get(role).cloned().unwrap_or_else(|| "front".to_owned());
        let groups: Vec<String> = match (role.as_str(), roles.get(role)) {
            ("key", Some(key)) => {
                let lit: Vec<String> = key.iter().filter(|g| on_point.contains(g)).cloned().collect();
                if lit.is_empty() { key.clone() } else { lit }
            }
            ("key", None) => front.clone(),
            (_, groups) => groups.cloned().unwrap_or_default(),
        };
        for group in groups {
            match out.iter_mut().find(|lit| lit.group == group) {
                Some(was) if was.level >= level => {}
                Some(was) => {
                    *was = Lit {
                        group,
                        level,
                        slot: slot.clone(),
                    }
                }
                None => out.push(Lit {
                    group,
                    level,
                    slot: slot.clone(),
                }),
            }
        }
    }
    out
}

/// The talking light on: each group of `layer` at its level (the level
/// entry nearest, the master making it exact) and in its slot's colour of
/// `preset` (the overlay's own, white), else the desk's whitest.
#[must_use]
pub fn presses(desk: &PhoneDesk, layer: &[Lit], preset: Option<&ignition_library::Preset>) -> Vec<DeskPress> {
    let mut out = Vec::new();
    for lit in layer {
        let Some(group) = desk.groups.iter().find(|g| g.name == lit.group) else {
            continue;
        };
        if let Some(seed) = group.column(Family::Level).and_then(|c| level_entry(c, lit.level)) {
            out.push(DeskPress::Select {
                column: seed.column,
                entry: seed.entry,
            });
            out.extend(seed.level.map(|value| DeskPress::Param {
                column: seed.column,
                param: DeskParam::Level,
                value,
            }));
        }
        if lit.level <= 0.0 {
            continue;
        }
        let Some(colour) = group.column(Family::Colour) else { continue };
        let entry = colour_entry(colour, preset, &lit.slot).map(|seed| seed.entry).or_else(|| {
            colour
                .entries
                .iter()
                .find(|e| !e.off && e.name.to_lowercase().contains("white"))
                .map(|e| e.id)
        });
        if let Some(entry) = entry {
            out.push(DeskPress::Select { column: colour.id, entry });
        }
    }
    out
}

/// The talking light off: the columns it took, given back (what plays is
/// then driven again over them).
#[must_use]
pub fn released(desk: &PhoneDesk, layer: &[Lit]) -> Vec<DeskPress> {
    layer
        .iter()
        .filter_map(|lit| desk.groups.iter().find(|g| g.name == lit.group))
        .flat_map(|group| {
            [Family::Level, Family::Colour]
                .into_iter()
                .filter_map(|family| group.column(family))
        })
        .map(|column| DeskPress::Release { column: column.id })
        .collect()
}
