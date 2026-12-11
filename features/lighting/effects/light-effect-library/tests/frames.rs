//! Frame tests: every shipped effect plays, frame for frame, what the Rust
//! version it was moved from played, through the show's own evaluator.
//!
//! `frames.golden` is a hash of every frame each Rust effect produced, in
//! two rooms (every role bound, unplaced; and Norco, placed), over 6 s at
//! 120 BPM, recorded before the Rust effects were deleted. An effect
//! whose golden changes on purpose is a new effect: give it a new line.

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
use light_show::recipe::{Show, expand_recipe_full};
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
    let expansion = expand_recipe_full(recipe, show, secs);
    let mut out: Vec<String> = expansion
        .emits
        .into_iter()
        .map(|e| {
            format!(
                "{} {:?} {:.4} {} {:?}",
                e.value.chan, e.value.attr, e.value.value, e.relative, e.intent
            )
        })
        .chain(
            expansion
                .focus_deltas
                .iter()
                .map(|d| format!("{} delta {:.4} {:.4} {:.4}", d.chan, d.delta.x, d.delta.y, d.delta.z)),
        )
        .chain(
            expansion
                .focus_points
                .iter()
                .map(|(chan, p)| format!("{chan} point {:.4} {:.4} {:.4}", p.x, p.y, p.z)),
        )
        .collect();
    out.sort();
    out
}

/// The song and the tap at 120 BPM.
fn speeds() -> SpeedMasters {
    [("Song".to_string(), 2.0), ("Tap".to_string(), 2.0)].into_iter().collect()
}

/// Norco, placed, with the shipped profile: what the pixel and room
/// effects need to light.
fn norco() -> show_cook::Stage {
    let data = lighting_data::root().join("data");
    let mut fixtures = light_fixture::Library::load_dir(data.join("fixtures"));
    fixtures.load_aliases(data.join("gdtf/aliases.json"));
    show_cook::Stage::from_venue(&data.join("venues/norco"), &data.join("profiles/ignition.ig-profile"), &fixtures).expect("Norco reads")
}

/// Every frame of `recipe` in both rooms, as one FNV-1a hash.
fn digest(recipe: &Recipe, shows: &[&Show<'_>]) -> (u64, bool) {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut lit = false;
    for show in shows {
        for tick in 0..96 {
            for line in frame(recipe, show, tick as f32 * 0.0625) {
                lit = true;
                for byte in line.bytes().chain(*b"\n") {
                    hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
                }
            }
        }
    }
    (hash, lit)
}

#[test]
fn every_shipped_effect_plays_its_golden_frames() {
    let room = room();
    let palettes = palettes();
    let speeds = speeds();
    let empty = light_patch::selection::EMPTY_RIG.clone();
    let plain = Show {
        palettes: &palettes,
        speeds: &speeds,
        roles: &room,
        ..Show::new(&room.groups, &empty)
    };
    let stage = norco();
    let placed = stage.show(&speeds);
    let golden = include_str!("frames.golden");
    let recipes = Library::shipped().recipes();
    let mut checked = 0;
    for line in golden.lines() {
        let (hash, name) = line.split_once(' ').unwrap();
        let recipe = recipes.get(name).unwrap_or_else(|| panic!("`{name}` is gone from the library"));
        let (ours, lit) = digest(recipe, &[&plain, &placed]);
        assert_eq!(format!("{ours:016x}"), hash, "`{name}` plays other frames than the Rust one did");
        assert!(lit, "`{name}` lights nothing in either room, so this proves nothing of it");
        checked += 1;
    }
    assert!(checked >= 139, "the golden covers the whole library");
}
