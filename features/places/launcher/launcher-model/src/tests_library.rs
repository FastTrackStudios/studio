//! Library looks on the busk: seeded onto a desk through the venue's
//! roles, and the live actions' picks by the look's energy bands.

use std::collections::BTreeMap;

use ignition_library::Library;

use crate::busk::Focus;
use crate::desk::{DeskColumn, DeskEntry, DeskGroup, Family, PhoneDesk, Whose};
use crate::library_looks::{band_at, hit_groups, hit_roles, in_band, role_groups, seed, strength_at};
use crate::live_fx::{FxItem, FxKind, Tagged};

fn entry(id: u32, name: &str, level: Option<f32>, off: bool, effect: Option<&str>) -> DeskEntry {
    DeskEntry { id, name: name.into(), swatch: Vec::new(), flash: false, live: false, held: false, off, level, effect: effect.map(str::to_owned), tags: Vec::new() }
}

fn column(id: u32, family: Family, entries: Vec<DeskEntry>) -> DeskColumn {
    DeskColumn { id, name: format!("{id}"), family, whose: Whose::Show, locked: false, active: false, level: 1.0, rate: 1.0, size: 1.0, phase: 0.0, entries }
}

/// A desk like Room 138's: each group a level column (Low, Half, Full,
/// OFF), a colour column (the scheme's slots and Deep Blue) and an FX
/// column holding `ember glow`.
fn desk() -> PhoneDesk {
    let groups = ["Tower Lamps", "Wall Bars", "Tree Faces", "Tree Colour", "Movers", "RockStrips"]
        .iter()
        .enumerate()
        .map(|(n, name)| {
            let base = u32::try_from(n).unwrap_or(0) * 10;
            DeskGroup {
                name: (*name).to_owned(),
                columns: vec![
                    column(base + 1, Family::Level, vec![entry(1, "Low", Some(0.25), false, None), entry(2, "Half", Some(0.5), false, None), entry(3, "Full", Some(1.0), false, None), entry(4, "OFF", None, true, None)]),
                    column(base + 2, Family::Colour, vec![entry(1, "Primary", None, false, None), entry(2, "Secondary", None, false, None), entry(3, "Tertiary", None, false, None), entry(4, "Deep Blue", None, false, None)]),
                    column(base + 3, Family::Fx, vec![entry(1, "Glow", None, false, Some("dtla glow"))]),
                ],
            }
        })
        .collect();
    let tags = |t: &[&str]| t.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
    PhoneDesk {
        groups,
        library: vec![
            ("dtla glow".into(), tags(&["continuous", "light", "glow", "ember", "glimmer"])),
            ("glimmer".into(), tags(&["hit", "light", "glimmer", "back"])),
            ("soft bump".into(), tags(&["hit", "medium", "soft-bump"])),
            ("blast".into(), tags(&["hit", "heavy", "blast", "white"])),
        ],
        ..PhoneDesk::default()
    }
}

/// Room 138's bindings, profile role → groups.
fn bindings() -> BTreeMap<String, Vec<String>> {
    [("Key", "Tree Faces"), ("Wash", "Tree Colour"), ("Back", "Wall Bars"), ("Towers", "Tower Lamps"), ("Movers", "Movers"), ("Floor", "RockStrips")]
        .iter()
        .map(|(r, g)| ((*r).to_owned(), vec![(*g).to_owned()]))
        .collect()
}

#[test]
fn roles_reach_the_venues_groups_and_fall_back_where_it_has_none() {
    let library = Library::shared();
    let roles = role_groups(library, &bindings());
    assert_eq!(roles["key"], ["Tree Faces"]);
    assert_eq!(roles["towers"], ["Tower Lamps"]);
    assert_eq!(roles["beams"], ["Movers"], "no beams: the movers");
    assert_eq!(roles["strobe"], ["Tree Colour"], "no strobe: the wash");
    assert!(!roles.contains_key("house"), "nothing stands in for the house");
}

#[test]
fn a_library_look_seeds_a_desk_look_through_the_roles() {
    let library = Library::shared();
    let roles = role_groups(library, &bindings());
    let desk = desk();
    let seeded = seed(library, "cinematic-hang", &desk, &roles, None).unwrap_or_else(|| panic!("no look"));
    assert_eq!(seeded.name, "Cinematic Hang");
    let names: Vec<&str> = seeded.steps.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Black", "Glow", "Bloom", "Bright", "Slam"]);
    assert_eq!(seeded.cells.len(), 5 * 4, "each step at dark, silhouette, ambient and all");
    assert_eq!(seeded.focus, Focus::Dark.at(), "it opens dark");
    assert_eq!(seeded.preset.as_deref(), Some("night"));
    let cell = |step: u8, focus: Focus| seeded.cells.iter().find(|c| c.step == step && c.focus == focus).unwrap_or_else(|| panic!("no cell"));
    let level_of = |step: u8, focus: Focus, column: u32| cell(step, focus).columns.iter().find(|c| c.column == column).map(|c| (c.entry, c.level));
    // Black: the back's level column is out.
    assert_eq!(level_of(0, Focus::All, 11), Some((4, None)), "Wall Bars off at Black");
    // Glow: the back (Wall Bars, 11) at 0.3 = Low (0.25) nearest, mastered up.
    let (entry, level) = level_of(1, Focus::All, 11).unwrap_or_default();
    assert_eq!(entry, 1);
    assert!((level.unwrap_or_default() * 0.25 - 0.3).abs() < 0.26, "{level:?}");
    // The key (Tree Faces, 21): never in the dark; at Slam and All, lit.
    assert_eq!(level_of(4, Focus::Dark, 21), Some((4, None)));
    assert!(level_of(4, Focus::All, 21).is_some());
    // Silhouette lifts the back from Glow on.
    let (lifted, master) = level_of(1, Focus::Silhouette, 11).unwrap_or_default();
    assert_eq!((lifted, master.map(|m| (m * 100.0).round())), (2, Some(100.0)), "back at half in silhouette");
    // Colour from the role's slot of the look's preset (Night).
    assert!(cell(2, Focus::All).columns.iter().any(|c| c.column == 12 && c.entry == 4), "Night's back, Deep Blue, by name");
    // A colour the desk has no entry for: the scheme slot it's written to.
    assert!(cell(2, Focus::All).columns.iter().any(|c| c.column == 32 && c.entry == 2), "the wash's accent (Amber): Secondary");
    // The continuous glow runs on the back from Glow, not at Black.
    assert!(cell(1, Focus::All).columns.iter().any(|c| c.column == 13 && c.entry == 1));
    assert!(!cell(0, Focus::All).columns.iter().any(|c| c.column == 13));
    assert!(seeded.missing.is_empty(), "{:?}", seeded.missing);
    // Its palettes become the desk look's include and exclude.
    let include = seeded.fx.iter().find(|(k, _, _)| *k == FxKind::Hit).map(|(_, i, _)| i.clone()).unwrap_or_default();
    assert!(include.iter().any(|t| t == "glimmer") && include.iter().any(|t| t == "blast"), "{include:?}");
}

#[test]
fn an_effect_the_desk_lacks_is_asked_for() {
    let library = Library::shared();
    let roles = role_groups(library, &bindings());
    let mut desk = desk();
    for group in &mut desk.groups {
        group.columns.retain(|c| c.family != Family::Fx);
        group.columns.push(column(90, Family::Fx, Vec::new()));
        break;
    }
    let seeded = seed(library, "cinematic-hang", &desk, &roles, Some("warm")).unwrap_or_else(|| panic!("no look"));
    assert_eq!(seeded.missing, [(90, "dtla glow".to_owned())]);
    assert_eq!(seeded.preset.as_deref(), Some("warm"));
}

#[test]
fn hits_follow_the_looks_bands_and_strength_curve() {
    let library = Library::shared();
    let (_, hang) = library.look_named("Cinematic Hang").unwrap_or_else(|| panic!("no look"));
    assert_eq!(band_at(hang, "hit", 0.2).map(|b| b.weight.as_str()), Some("light"));
    assert_eq!(band_at(hang, "hit", 0.7).map(|b| b.weight.as_str()), Some("medium"));
    assert_eq!(band_at(hang, "hit", 0.95).map(|b| b.weight.as_str()), Some("heavy"));
    let choices: Vec<Tagged> = desk().library.iter().map(|(name, tags)| Tagged { item: FxItem::Effect(name.clone()), tags: tags.clone() }).collect();
    let names = |energy: f32| in_band(hang, FxKind::Hit, energy, &choices).into_iter().map(|t| t.item.name().to_owned()).collect::<Vec<_>>();
    assert_eq!(names(0.2), ["glimmer"], "low: a glimmer");
    assert_eq!(names(0.7), ["soft bump"], "the middle: a soft bump");
    assert_eq!(names(1.0), ["blast"], "the top: a blast");
    assert!((strength_at(hang, 0.0) - 0.15).abs() < 1e-6 && (strength_at(hang, 1.0) - 1.0).abs() < 1e-6);
    assert!(strength_at(hang, 0.25) > 0.15 && strength_at(hang, 0.25) < 0.35);
}

#[test]
fn a_hit_widens_with_energy_and_never_lights_faces_in_silhouette() {
    let roles = role_groups(Library::shared(), &bindings());
    let low = hit_groups(&roles, &hit_roles(0.1, Focus::All));
    assert!(low.contains(&"Wall Bars".to_owned()) && !low.contains(&"Tree Faces".to_owned()));
    let high = hit_groups(&roles, &hit_roles(1.0, Focus::All));
    assert!(high.contains(&"Tree Faces".to_owned()) && high.len() > low.len());
    let dark = hit_groups(&roles, &hit_roles(1.0, Focus::Silhouette));
    assert!(!dark.contains(&"Tree Faces".to_owned()));
}

/// The next FX a pad shows is the one its press fires, and with a library
/// look playing it is picked from the band at the energy now.
#[test]
fn the_next_fx_shown_is_the_band_pick_a_press_fires() {
    use crate::busk::{Busk, BuskPress, Change};
    use crate::live_fx::next_fx;
    let mut desk = desk();
    desk.live_fx = vec![(FxKind::Hit, vec!["hit".into()])];
    let mut busk = Busk::default();
    busk.press(BuskPress::Change { change: Change::Look(Some("Cinematic Hang".into())), at: 0.0 });
    busk.press(BuskPress::Change { change: Change::Energy(0.2), at: 0.0 });
    let low = desk.choices_at(FxKind::Hit, busk.look.as_deref(), busk.energy);
    let shown = next_fx(&busk, FxKind::Hit, &low, 5_000.0).unwrap_or_else(|| panic!("nothing to hit"));
    assert_eq!(shown.item, FxItem::Effect("glimmer".into()), "low energy: a glimmer");
    assert_eq!(next_fx(&busk, FxKind::Hit, &low, 5_000.0), Some(shown.clone()), "shown twice, the same");
    busk.press(BuskPress::Change { change: Change::Energy(1.0), at: 0.0 });
    let top = desk.choices_at(FxKind::Hit, busk.look.as_deref(), busk.energy);
    assert_eq!(next_fx(&busk, FxKind::Hit, &top, 5_000.0).map(|t| t.item), Some(FxItem::Effect("blast".into())), "the top: a blast");
    // A look not from the library: the whole palette.
    assert_eq!(desk.choices_at(FxKind::Hit, Some("Verse"), 0.2).len(), 3);
}
