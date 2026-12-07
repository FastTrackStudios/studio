//! Frame tests: every effect moved out of Rust plays, frame for frame, what
//! the Rust version played, through the show's own evaluator.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "integration test — see docs/ops/clippy.md"
)]

use std::collections::BTreeMap;

use light_effect_library::Library;
use light_patch::selection::Roles;
use light_patch::{Group, Selection};
use light_show::Recipe;
use light_show::recipe::{Show, expand_recipe};
use light_show::step::SpeedMasters;

/// A room that binds every role to a group of eight fixtures.
struct Room {
    groups: Vec<Group>,
    roles: BTreeMap<String, Selection>,
}

impl Roles for Room {
    fn role(&self, name: &str) -> Option<&Selection> {
        self.roles.get(name)
    }
}

const ROLES: &[&str] = &[
    "Wash",
    "Movers",
    "Key",
    "Back",
    "Audience",
    "Band Wall",
    "Strip",
    "Strips",
    "Beams",
    "Blinders",
    "Strobes",
    "Floor",
    "Spots",
    "Pixels",
    "Matrix",
    "Towers",
    "Wall Bars",
    "Vocal",
    "Drums",
];

fn room() -> Room {
    let mut groups = Vec::new();
    let mut roles = BTreeMap::new();
    for (i, role) in ROLES.iter().enumerate() {
        let base = 100 * (u32::try_from(i).unwrap() + 1);
        groups.push(Group {
            name: format!("{role} group"),
            chans: (base..base + 8).collect(),
        });
        roles.insert((*role).to_string(), Selection::Group(format!("{role} group")));
    }
    Room { groups, roles }
}

fn palettes() -> light_colour::Palettes {
    let profile: light_show::profile::Profile = serde_json::from_str(lighting_data::IGNITION_PROFILE).unwrap_or_default();
    light_colour::Palettes {
        colors: profile.colors,
        ..Default::default()
    }
}

/// Every emit of `recipe` at `secs`, sorted, as text rounded to 1e-4 so an
/// f64 Luau table and an f32 Rust one compare.
fn frame(recipe: &Recipe, show: &Show<'_>, secs: f32) -> Vec<String> {
    let mut out: Vec<String> = expand_recipe(recipe, show, secs)
        .into_iter()
        .map(|e| {
            format!(
                "{} {:?} {:.4} {} {:?}",
                e.value.chan, e.value.attr, e.value.value, e.relative, e.intent
            )
        })
        .collect();
    out.sort();
    out
}

/// The effects whose Rust version still exists to compare with.
fn compared() -> Vec<(String, Recipe, Recipe)> {
    let library = Library::shipped();
    let rust = light_effects::effects::library();
    library
        .recipes()
        .into_iter()
        .filter_map(|(name, luau)| rust.get(&name).map(|r| (name, r.clone(), luau)))
        .collect()
}

#[test]
fn every_moved_effect_plays_what_the_rust_one_did() {
    let room = room();
    let palettes = palettes();
    let speeds: SpeedMasters = [("Song".to_string(), 2.0), ("Tap".to_string(), 2.0)].into_iter().collect();
    let empty = light_patch::selection::EMPTY_RIG.clone();
    let show = Show {
        palettes: &palettes,
        speeds: &speeds,
        roles: &room,
        ..Show::new(&room.groups, &empty)
    };
    let compared = compared();
    assert!(compared.iter().any(|(name, _, _)| name == "chase"), "chase is compared");
    for (name, rust, luau) in &compared {
        for tick in 0..96 {
            let secs = tick as f32 * 0.0625;
            assert_eq!(frame(rust, &show, secs), frame(luau, &show, secs), "`{name}` at {secs} s");
        }
        assert!(!frame(rust, &show, 0.3).is_empty(), "`{name}` lights something");
    }
}

#[test]
fn every_moved_effect_keeps_its_family_and_note() {
    let library = Library::shipped();
    let notes = library.notes();
    let rust = light_effects::effects::notes();
    for (name, note) in &notes {
        if let Some(old) = rust.get(name) {
            assert_eq!(note, old, "`{name}`'s note");
        }
    }
}
