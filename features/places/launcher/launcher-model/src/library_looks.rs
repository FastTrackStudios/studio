//! Ignition's library looks on the busk (docs/ignition/concepts.md,
//! "Looks"): a look of the factory library seeded onto the show's desk
//! from what each role does in it, its energy steps and focus, through the
//! venue's roles; and, while a library look plays, what each live action
//! picks at the energy now (its palette's band), how strong, and where.
//!
//! Pure: the app hands in the desk (as a phone shows it) and which groups
//! play each role; the answers are plain values it turns into desk
//! actions. The library is `ignition_library::Library::shared()`.

use std::collections::BTreeMap;

use ignition_library::{Band, Library, Look};

use crate::busk::Focus;
use crate::desk::{DeskColumn, Family, PhoneDesk};
use crate::live_fx::{FxKind, Tagged};
use crate::looks::Step;

/// A library look as the Looks page lists it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LibraryLook {
    /// Its id (the file's stem): `cinematic-hang`.
    pub id: String,
    pub name: String,
    /// A hold (Walk-in, Blue Out, Black Out) rather than a look.
    pub hold: bool,
    /// An overlay (House / Talking): laid over what plays, the Talking
    /// toggle, never the look.
    pub overlay: bool,
    /// What it is for, a line.
    pub intent: String,
}

/// The library's looks, looks first, then the overlays, then the holds.
#[must_use]
pub fn listed(library: &Library) -> Vec<LibraryLook> {
    let mut out: Vec<LibraryLook> = library
        .looks
        .iter()
        .map(|(id, look)| LibraryLook {
            id: id.clone(),
            name: look.name.clone(),
            hold: look.kind == "hold",
            overlay: look.kind == "overlay",
            intent: look.intent.clone(),
        })
        .collect();
    out.sort_by_key(|look| (look.hold, look.overlay));
    out
}

/// Which of the desk's groups play each library role on this venue: its
/// bindings (profile role name → its groups), each library role reached
/// through its own profile role, else through the library's fallback
/// chain ([`ignition_library::resolve`]).
#[must_use]
pub fn role_groups(library: &Library, bindings: &BTreeMap<String, Vec<String>>) -> BTreeMap<String, Vec<String>> {
    let mut venue = ignition_library::Venue {
        name: String::new(),
        about: String::new(),
        strobe_ceiling_hz: 0,
        roles: BTreeMap::new(),
        missing: Vec::new(),
        sides: String::new(),
        points: Vec::new(),
    };
    for role in &library.roles {
        if let Some(groups) = role.profile_role.as_ref().and_then(|p| bindings.get(p)).filter(|g| !g.is_empty()) {
            venue.roles.insert(role.id.clone(), groups.clone());
        }
    }
    library
        .roles
        .iter()
        .filter_map(|role| match ignition_library::resolve(library, &venue, &role.id) {
            ignition_library::Resolved::Groups(groups) | ignition_library::Resolved::Fallback { groups, .. } => {
                Some((role.id.clone(), groups))
            }
            ignition_library::Resolved::Unmapped => None,
        })
        .collect()
}

/// One column of a seeded cell: the entry live in it and, for a level,
/// the column's master making the entry's level the step's exactly.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SeedColumn {
    pub column: u32,
    pub entry: u32,
    pub level: Option<f32>,
}

/// One cell of a seeded look: at a step and a focus, its columns.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SeedCell {
    pub step: u8,
    pub focus: Focus,
    pub columns: Vec<SeedColumn>,
}

/// A library look as the desk's: what to store, what it opens at, and the
/// effects its continuous layer needs that the desk has no entry for yet
/// (an FX column, the effect): add them, then seed again.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Seeded {
    pub name: String,
    pub steps: Vec<Step>,
    pub cells: Vec<SeedCell>,
    /// Each live FX kind's tags it adds and leaves out.
    pub fx: Vec<(FxKind, Vec<String>, Vec<String>)>,
    /// The focus it opens at, 0 to 1.
    pub focus: f32,
    /// The colour preset it plays unless another is chosen (a library
    /// preset's id; none for `song`, the song's own).
    pub preset: Option<String>,
    pub missing: Vec<(u32, String)>,
}

/// The focus steps a seeded look records: Lead is left to the busk's
/// front layer (the lead points lit over the nearest recorded cell).
pub const SEEDED_FOCUS: [Focus; 4] = [Focus::Dark, Focus::Silhouette, Focus::Ambient, Focus::All];

/// A role's level at `focus`, from its level at the step: no front light
/// in the dark and in silhouette (the back lifted there), a low front in
/// ambient.
#[must_use]
pub fn at_focus(role: &str, level: f32, focus: Focus) -> f32 {
    let front = matches!(role, "key");
    let behind = matches!(role, "back" | "towers");
    match focus {
        Focus::Dark if front => 0.0,
        Focus::Silhouette if front => 0.0,
        Focus::Silhouette if behind && level > 0.0 => level.max(0.5),
        Focus::Ambient if front => level.min(0.3),
        _ => level,
    }
}

/// A role's level at a step: the step's; for a role it doesn't name, the
/// role its words say it plays as (`"as back: …"`); towers as the back and
/// movers as the beams (a look writes levels for the role, the venue's
/// towers and movers follow it); a key the look leaves to focus (`"per
/// focus"`, `"per the hold"`) full, so focus clips it; else off.
#[must_use]
pub fn step_level(look: &Look, step: &ignition_library::format::Step, role: &str) -> f32 {
    if let Some(level) = step.levels.get(role) {
        return *level;
    }
    let words = look.roles.get(role).map_or("", String::as_str);
    let named = words
        .strip_prefix("as ")
        .and_then(|rest| rest.split([':', ',', ' ']).next())
        .filter(|r| step.levels.contains_key(*r));
    let like = named.or(match role {
        "towers" => Some("back"),
        "movers" => Some("beams"),
        _ => None,
    });
    if let Some(level) = like.and_then(|r| step.levels.get(r)) {
        return *level;
    }
    if role == "key" && (words.contains("per focus") || words.contains("per the hold")) {
        return 1.0;
    }
    0.0
}

/// The preset slot a role takes its colour from when the look says none.
fn default_slot(role: &str) -> &'static str {
    match role {
        "key" | "audience" | "house" => "front",
        "back" | "towers" | "beams" | "movers" => "back",
        "blinders" | "strobe" => "hit",
        _ => "accent",
    }
}

/// The desk's colour entries a preset slot is reached by when no entry is
/// named its colour: the scheme slot it is written into (the busk writes a
/// library preset's back, accent, front and hit there).
#[must_use]
pub fn scheme_slot(slot: &str) -> &'static str {
    match slot {
        "back" => "Primary",
        "accent" => "Secondary",
        "front" => "Tertiary",
        _ => "Accent",
    }
}

/// A desk group's column of `family`.
fn column_of<'d>(desk: &'d PhoneDesk, group: &str, family: Family) -> Option<&'d DeskColumn> {
    desk.groups.iter().find(|g| g.name == group).and_then(|g| g.column(family))
}

/// The column's fullest level entry and the master that makes it `level`
/// exactly (0: dark, at a master of 0). Every step of a look plays the
/// same entry in a column, so the energy fader fades between steps rather
/// than snapping from one entry to another at the halfway point (owner,
/// 2026-12-15: a fade from Even to Soft dropped in one jump). A column with
/// no level entry: its off.
pub(crate) fn level_entry(column: &DeskColumn, level: f32) -> Option<SeedColumn> {
    let fullest = column
        .entries
        .iter()
        .filter(|e| !e.off && e.level.is_some_and(|l| l > 0.0))
        .max_by(|a, b| a.level.unwrap_or(1.0).total_cmp(&b.level.unwrap_or(1.0)));
    match fullest {
        Some(entry) => {
            let made = entry.level.unwrap_or(1.0);
            Some(SeedColumn {
                column: column.id,
                entry: entry.id,
                level: Some((level.max(0.0) / made).clamp(0.0, 1.0)),
            })
        }
        None => {
            let off = column.entries.iter().find(|e| e.off)?;
            Some(SeedColumn {
                column: column.id,
                entry: off.id,
                level: None,
            })
        }
    }
}

/// The colour entry for `slot` of `preset`: the entry named its colour,
/// else the scheme slot's.
pub(crate) fn colour_entry(column: &DeskColumn, preset: Option<&ignition_library::Preset>, slot: &str) -> Option<SeedColumn> {
    let colour = preset.and_then(|p| p.slots.get(slot));
    let named = colour.and_then(|c| column.entries.iter().find(|e| e.name.eq_ignore_ascii_case(c)));
    let entry = named.or_else(|| column.entries.iter().find(|e| e.name == scheme_slot(slot)))?;
    Some(SeedColumn {
        column: column.id,
        entry: entry.id,
        level: None,
    })
}

/// The library effect a continuous layer plays: the first (by name)
/// carrying one of `tags`.
fn continuous_effect<'d>(desk: &'d PhoneDesk, tags: &[String]) -> Option<&'d str> {
    // The effect carrying the most of the tags, one that runs under a look
    // (kind continuous or move) before one a live action fires; ties by name.
    let score = |own: &[String]| {
        let matched = own.iter().filter(|t| tags.contains(t)).count();
        let runs = own.iter().any(|t| t == "continuous" || t == "move");
        let fired = own
            .iter()
            .any(|t| matches!(t.as_str(), "hit" | "fill" | "build" | "stop" | "ending" | "transition"));
        (matched, runs, !fired)
    };
    desk.library
        .iter()
        .filter(|(_, own)| own.iter().any(|t| tags.contains(t)))
        .max_by(|(a, own_a), (b, own_b)| score(own_a).cmp(&score(own_b)).then_with(|| b.cmp(a)))
        .map(|(name, _)| name.as_str())
}

/// The live FX kinds an action's palette feeds.
#[must_use]
pub fn kinds_of(action: &str) -> &'static [FxKind] {
    match action {
        "hit" => &[FxKind::Hit],
        "fill" => &[FxKind::Fill],
        "build" => &[FxKind::Build],
        "stop" => &[FxKind::Stop],
        "ending" => &[FxKind::Final, FxKind::Swell],
        _ => &[],
    }
}

/// The action a live FX kind is in a look's palettes.
#[must_use]
pub fn action_of(kind: FxKind) -> &'static str {
    match kind {
        FxKind::Hit => "hit",
        FxKind::Fill => "fill",
        FxKind::Build => "build",
        FxKind::Stop => "stop",
        FxKind::Final | FxKind::Swell => "ending",
    }
}

/// The library look `id` seeded onto `desk`: each step at each of
/// [`SEEDED_FOCUS`], each role's groups' level (the step's, by focus),
/// colour (the role's preset slot of `preset`, else the look's default
/// preset) and, from the step it starts at, its continuous effect.
#[must_use]
pub fn seed(library: &Library, id: &str, desk: &PhoneDesk, roles: &BTreeMap<String, Vec<String>>, preset: Option<&str>) -> Option<Seeded> {
    let look = library.looks.get(id)?;
    let preset_id = preset.unwrap_or(&look.default_preset);
    let colours = library.presets.get(preset_id);
    let mut seeded = Seeded {
        name: look.name.clone(),
        steps: look
            .steps
            .iter()
            .enumerate()
            .map(|(n, s)| Step {
                id: u8::try_from(n).unwrap_or(u8::MAX),
                name: s.name.clone(),
                at: s.at,
            })
            .collect(),
        focus: look.focus.get("default").map_or(1.0, |f| focus_named(f).at()),
        preset: colours.map(|_| preset_id.to_owned()),
        ..Seeded::default()
    };
    let mut named: Vec<&String> = look.roles.keys().collect();
    for step in &look.steps {
        named.extend(step.levels.keys().filter(|r| !look.roles.contains_key(*r)));
    }
    for (n, step) in look.steps.iter().enumerate() {
        let step_id = u8::try_from(n).unwrap_or(u8::MAX);
        for focus in SEEDED_FOCUS {
            let mut columns: Vec<SeedColumn> = Vec::new();
            let put = |one: SeedColumn, columns: &mut Vec<SeedColumn>| match columns.iter_mut().find(|c| c.column == one.column) {
                // A group two roles share takes the higher level.
                Some(was) if was.level.unwrap_or(1.0) >= one.level.unwrap_or(1.0) => {}
                Some(was) => *was = one,
                None => columns.push(one),
            };
            for role in &named {
                let level = at_focus(role, step_level(look, step, role), focus);
                for group in roles.get(*role).into_iter().flatten() {
                    if let Some(one) = column_of(desk, group, Family::Level).and_then(|c| level_entry(c, level)) {
                        put(one, &mut columns);
                    }
                    if level <= 0.0 {
                        continue;
                    }
                    let slot = look.colour_slots.get(*role).map_or_else(|| default_slot(role), String::as_str);
                    if let Some(one) = column_of(desk, group, Family::Colour).and_then(|c| colour_entry(c, colours, slot)) {
                        put(one, &mut columns);
                    }
                    let runs = look.continuous.iter().filter(|c| {
                        c.roles.iter().any(|r| r == *role) && look.steps.iter().position(|s| s.name == c.from).is_some_and(|from| n >= from)
                    });
                    for run in runs {
                        let (Some(effect), Some(fx)) = (continuous_effect(desk, &run.tags), column_of(desk, group, Family::Fx)) else {
                            continue;
                        };
                        match fx.entries.iter().find(|e| e.effect.as_deref() == Some(effect)) {
                            Some(entry) => put(
                                SeedColumn {
                                    column: fx.id,
                                    entry: entry.id,
                                    level: None,
                                },
                                &mut columns,
                            ),
                            None if !seeded.missing.iter().any(|(c, e)| *c == fx.id && e == effect) => {
                                seeded.missing.push((fx.id, effect.to_owned()))
                            }
                            None => {}
                        }
                    }
                }
            }
            seeded.cells.push(SeedCell {
                step: step_id,
                focus,
                columns,
            });
        }
    }
    for (action, bands) in &look.palettes {
        let mut include: Vec<String> = look.include.clone();
        for tag in bands.iter().flat_map(|b| &b.any) {
            if !include.contains(tag) {
                include.push(tag.clone());
            }
        }
        for kind in kinds_of(action) {
            seeded.fx.push((*kind, include.clone(), look.exclude.clone()));
        }
    }
    Some(seeded)
}

/// A focus by its name in the library (`dark`, `silhouette`…). An older
/// file's `talking` is the Talking toggle now ([`is_talking`]), not a
/// focus: it reads as All.
#[must_use]
pub fn focus_named(name: &str) -> Focus {
    match name {
        "dark" => Focus::Dark,
        "silhouette" => Focus::Silhouette,
        "ambient" => Focus::Ambient,
        "lead" => Focus::Lead,
        _ => Focus::All,
    }
}

/// An older file's `talking` focus: the Talking toggle on.
#[must_use]
pub fn is_talking(focus: &str) -> bool {
    focus == "talking"
}

/// The kinds an effect may say it is (docs/ignition/concepts.md, "Effects").
const KINDS: [&str; 8] = ["hit", "fill", "build", "stop", "ending", "transition", "move", "continuous"];

/// The band of `look`'s `action` palette at `energy`: the last whose range
/// holds it (bands overlap at their edges; the heavier, later one wins).
#[must_use]
pub fn band_at<'l>(look: &'l Look, action: &str, energy: f32) -> Option<&'l Band> {
    let bands = look.palettes.get(action)?;
    let energy = energy.clamp(0.0, 1.0);
    bands
        .iter()
        .rev()
        .find(|b| energy >= b.energy[0] && energy <= b.energy[1])
        .or_else(|| bands.iter().min_by(|a, b| distance(a, energy).total_cmp(&distance(b, energy))))
}

fn distance(band: &Band, energy: f32) -> f32 {
    if energy < band.energy[0] {
        band.energy[0] - energy
    } else {
        energy - band.energy[1]
    }
}

/// What `kind` picks from while library look `look` plays at `energy`:
/// of `choices` (the desk's palette for it), those the band at `energy`
/// selects (its weight and any of its tags); all of `choices` when the
/// band selects none of them or the look has no band for it.
#[must_use]
pub fn in_band(look: &Look, kind: FxKind, energy: f32, choices: &[Tagged]) -> Vec<Tagged> {
    let Some(band) = band_at(look, action_of(kind), energy) else {
        return choices.to_vec();
    };
    let picked = of_band(band, kind, choices);
    if picked.is_empty() { choices.to_vec() } else { picked }
}

/// Of `choices`, those `band` selects for `kind`: its weight and any of
/// its tags; an effect that says its kind plays only as that kind's
/// action (a continuous glimmer isn't a hit).
#[must_use]
pub fn of_band(band: &Band, kind: FxKind, choices: &[Tagged]) -> Vec<Tagged> {
    let of_kind = |c: &Tagged| !c.tags.iter().any(|t| KINDS.contains(&t.as_str())) || c.tags.iter().any(|t| t == action_of(kind));
    choices
        .iter()
        .filter(|c| of_kind(c) && c.tags.contains(&band.weight) && c.tags.iter().any(|t| band.any.contains(t)))
        .cloned()
        .collect()
}

/// How much of library look `look` plays at `energy`: below its first
/// step it fades, `energy / first.at`, to dark at 0 (the energy fader is
/// also the intensity, docs/ignition/concepts.md "Energy"); from the first
/// step on, all of it.
#[must_use]
pub fn intensity_at(look: &Look, energy: f32) -> f32 {
    let steps: Vec<Step> = look
        .steps
        .iter()
        .map(|s| Step {
            id: 0,
            name: s.name.clone(),
            at: s.at,
        })
        .collect();
    crate::looks::intensity(&steps, energy)
}

/// A hit's strength at `energy`: `look`'s `hit_strength` curve
/// (`[energy, strength]` points, straight between them; 1 with none),
/// faded with the look below its first step ([`intensity_at`]).
#[must_use]
pub fn strength_at(look: &Look, energy: f32) -> f32 {
    curve_at(look, energy) * intensity_at(look, energy)
}

fn curve_at(look: &Look, energy: f32) -> f32 {
    let curve = &look.hit_strength;
    let (Some(first), Some(last)) = (curve.first(), curve.last()) else {
        return 1.0;
    };
    if energy <= first[0] {
        return first[1];
    }
    if energy >= last[0] {
        return last[1];
    }
    curve
        .windows(2)
        .find(|w| energy >= w[0][0] && energy <= w[1][0])
        .map_or(last[1], |w| {
            let t = if w[1][0] > w[0][0] {
                (energy - w[0][0]) / (w[1][0] - w[0][0])
            } else {
                0.0
            };
            w[0][1] + (w[1][1] - w[0][1]) * t
        })
}

/// The roles a hit reaches at `energy` and `focus`: it widens lead →
/// back → all as energy rises, and never lights the front in the dark or
/// in silhouette (docs/ignition/concepts.md, "Energy-relative hits").
#[must_use]
pub fn hit_roles(energy: f32, focus: Focus) -> Vec<&'static str> {
    let mut roles: Vec<&'static str> = if energy < 0.35 {
        vec!["back", "towers", "bars"]
    } else if energy < 0.7 {
        vec!["back", "towers", "bars", "floor", "beams", "movers", "wash"]
    } else {
        vec![
            "back", "towers", "bars", "floor", "beams", "movers", "wash", "key", "audience", "blinders", "strobe",
        ]
    };
    if matches!(focus, Focus::Dark | Focus::Silhouette) {
        roles.retain(|r| !matches!(*r, "key" | "audience"));
    }
    roles
}

/// The desk groups a hit plays on: those of `roles` on this venue.
#[must_use]
pub fn hit_groups(roles: &BTreeMap<String, Vec<String>>, reach: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for group in reach.iter().filter_map(|r| roles.get(*r)).flatten() {
        if !out.contains(group) {
            out.push(group.clone());
        }
    }
    out
}
