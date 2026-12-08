//! A cue list in the `show` contract's terms and back, and the state of
//! every fixture at a bar: the seam between the show as a person edits it
//! (`show`) and the cooking here.
//!
//! A cue's recipes become [`show::Part`]s: a library effect with only the
//! fields a person sets is an `Effect`, a bundle a `Bundle`, a look a
//! `Look`; anything else (an inline recipe, an effect with tricks, a
//! filter, its own speed or cue timing) is carried as the file's JSON.
//! A `fan` and the list's triggers are carried the same way. Nothing is
//! lost: `a_real_songs_cue_list_round_trips` checks it on Bye Bye Bye.

use std::collections::HashMap;

use fixture::{Attribute, ChanId};
use show::{CueId, CueListId, EffectPart, Json, Part};

use crate::cue::{Cue, CueList, CuePlayer};
use crate::music::Bars;
use crate::recipe::{RecipeRef, Show};

/// Why a contract cue couldn't become a playing one: a carried JSON piece
/// that doesn't read.
#[derive(Debug)]
pub struct FromContractError {
    pub cue: String,
    pub source: serde_json::Error,
}

impl std::fmt::Display for FromContractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cue {}: {}", self.cue, self.source)
    }
}

impl std::error::Error for FromContractError {}

fn json(value: &impl serde::Serialize) -> Json {
    Json(serde_json::to_string(value).expect("a show value always serialises"))
}

fn part_of(recipe: &RecipeRef) -> Part {
    match recipe {
        RecipeRef::Named {
            effect,
            name,
            note,
            cue_timing: None,
            target,
            bars,
            tricks: None,
            params,
            filter: None,
            speed: None,
        } => Part::Effect(EffectPart {
            effect: effect.clone(),
            name: name.clone(),
            note: note.clone(),
            target: target.clone(),
            bars: *bars,
            params: params.clone(),
        }),
        RecipeRef::Bundle { bundle, target } => Part::Bundle {
            bundle: bundle.clone(),
            target: target.clone(),
        },
        RecipeRef::Look { look } => Part::Look { look: look.clone() },
        RecipeRef::Named { .. } | RecipeRef::Inline(_) => Part::Recipe { recipe: json(recipe) },
    }
}

fn recipe_of(part: &Part) -> Result<RecipeRef, serde_json::Error> {
    Ok(match part {
        Part::Effect(effect) => RecipeRef::Named {
            effect: effect.effect.clone(),
            name: effect.name.clone(),
            note: effect.note.clone(),
            cue_timing: None,
            target: effect.target.clone(),
            bars: effect.bars,
            tricks: None,
            params: effect.params.clone(),
            filter: None,
            speed: None,
        },
        Part::Bundle { bundle, target } => RecipeRef::Bundle {
            bundle: bundle.clone(),
            target: target.clone(),
        },
        Part::Look { look } => RecipeRef::Look { look: look.clone() },
        Part::Recipe { recipe } => serde_json::from_str(&recipe.0)?,
    })
}

/// A cue in the contract's terms, with the id `id`.
#[must_use]
pub fn to_contract(cue: &Cue, id: CueId) -> show::Cue {
    show::Cue {
        id,
        name: cue.name.clone(),
        number: cue.number,
        note: cue.note.clone(),
        appearance: cue.appearance.clone(),
        fade_secs: cue.fade_secs,
        values: cue.values.clone(),
        parts: cue.recipes.iter().map(part_of).collect(),
        block: cue.block,
        at: cue.at.clone(),
        resolved: cue.resolved,
        timing: cue.timing,
        timing_overrides: cue.timing_overrides.clone(),
        break_: cue.break_.clone(),
        fan: cue.fan.map(|fan| {
            json(&CarriedFan {
                fan,
                tricks: cue.fan_tricks.clone(),
            })
        }),
        mib: cue.mib,
        assert: cue.assert,
        cue_only: cue.cue_only,
        release: cue.release.clone(),
        morph: cue.morph,
        trig: cue.trig.clone(),
        commands: cue.commands.clone(),
    }
}

/// A cue's fan as the contract carries it: the fan with its own tricks
/// (`{"delay":…,"fade":…,"tricks":[…]}`; without tricks, the fan alone).
#[derive(serde::Serialize, serde::Deserialize)]
struct CarriedFan {
    #[serde(flatten)]
    fan: crate::cue::CueFan,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tricks: Vec<crate::tricks::Trick>,
}

/// A contract cue as one this crate plays.
///
/// # Errors
/// A carried recipe or fan that doesn't read as one.
pub fn from_contract(cue: &show::Cue) -> Result<Cue, FromContractError> {
    let failed = |source| FromContractError {
        cue: cue.name.clone(),
        source,
    };
    let carried: Option<CarriedFan> = cue
        .fan
        .as_ref()
        .map(|fan| serde_json::from_str(&fan.0))
        .transpose()
        .map_err(failed)?;
    Ok(Cue {
        name: cue.name.clone(),
        number: cue.number,
        note: cue.note.clone(),
        appearance: cue.appearance.clone(),
        fade_secs: cue.fade_secs,
        values: cue.values.clone(),
        recipes: cue.parts.iter().map(recipe_of).collect::<Result<_, _>>().map_err(failed)?,
        block: cue.block,
        at: cue.at.clone(),
        resolved: cue.resolved,
        timing: cue.timing,
        timing_overrides: cue.timing_overrides.clone(),
        break_: cue.break_.clone(),
        fan: carried.as_ref().map(|c| c.fan),
        fan_tricks: carried.map(|c| c.tricks).unwrap_or_default(),
        mib: cue.mib,
        assert: cue.assert,
        cue_only: cue.cue_only,
        release: cue.release.clone(),
        morph: cue.morph,
        trig: cue.trig.clone(),
        commands: cue.commands.clone(),
    })
}

/// A cue list in the contract's terms: the list `id`, its cues given ids
/// `first_cue`, `first_cue + 1`, … in order.
#[must_use]
pub fn list_to_contract(list: &CueList, id: CueListId, first_cue: u64) -> show::CueList {
    show::CueList {
        id,
        name: list.name.clone(),
        cues: list
            .cues
            .iter()
            .zip(first_cue..)
            .map(|(cue, n)| to_contract(cue, CueId(n)))
            .collect(),
        triggers: list.triggers.iter().map(json).collect(),
        wrap: list.wrap,
        restart: list.restart,
    }
}

/// A contract cue list as one this crate plays.
///
/// # Errors
/// A carried recipe, fan or trigger that doesn't read.
pub fn list_from_contract(list: &show::CueList) -> Result<CueList, FromContractError> {
    let triggers = list
        .triggers
        .iter()
        .map(|t| serde_json::from_str(&t.0))
        .collect::<Result<_, _>>()
        .map_err(|source| FromContractError {
            cue: list.name.clone(),
            source,
        })?;
    Ok(CueList {
        name: list.name.clone(),
        cues: list.cues.iter().map(from_contract).collect::<Result<_, _>>()?,
        triggers,
        wrap: list.wrap,
        restart: list.restart,
    })
}

/// Every fixture attribute's value at bar `at` of `list`, as if the list
/// had played to there and every fade had finished: the old player's seek
/// (`CuePlayer::seek`, "seek, don't fire") and output, wrapped, not
/// rewritten. Values are attribute-space (0 to 1; pan and tilt in
/// degrees), before the priority stack and DMX encoding.
#[must_use]
pub fn state_at(list: &CueList, show: &Show<'_>, at: Bars) -> HashMap<(ChanId, Attribute), f32> {
    let mut player = CuePlayer::from_list(list);
    player.seek(at, show);
    player.output(show)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bye_bye_bye() -> CueList {
        let text = std::fs::read_to_string(lighting_data::root().join("data/songs/bye-bye-bye.json")).expect("the song's cue list");
        serde_json::from_str(&text).expect("a cue list")
    }

    #[test]
    fn a_real_songs_cue_list_round_trips() {
        let list = bye_bye_bye();
        let contract = list_to_contract(&list, CueListId(1), 1);
        assert_eq!(contract.cues.len(), list.cues.len());
        let back = list_from_contract(&contract).expect("reads back");
        assert_eq!(
            serde_json::to_value(&back).expect("json"),
            serde_json::to_value(&list).expect("json"),
            "nothing is lost"
        );
        // And the contract's own JSON reads back as itself.
        let text = serde_json::to_string(&contract).expect("json");
        assert_eq!(serde_json::from_str::<show::CueList>(&text).expect("reads"), contract);
    }

    #[test]
    fn plain_effects_become_effect_parts_and_the_rest_is_carried() {
        let contract = list_to_contract(&bye_bye_bye(), CueListId(1), 1);
        let (mut effects, mut looks, mut carried) = (0, 0, 0);
        for part in contract.cues.iter().flat_map(|c| &c.parts) {
            match part {
                Part::Effect(_) => effects += 1,
                Part::Look { .. } => looks += 1,
                Part::Recipe { .. } => carried += 1,
                Part::Bundle { .. } => {}
            }
        }
        assert!(effects > 0 && looks > 0 && carried > 0, "{effects} {looks} {carried}");
    }
}

/// A profile's playable part (and a venue's palettes) as the `show`
/// contract carries it: each effect, bundle, look and trick, and each named
/// colour, as its JSON; the palettes whole.
#[must_use]
pub fn library_to_contract(profile: &crate::profile::Profile, palettes: Option<&light_colour::Palettes>) -> show::Library {
    show::Library {
        name: profile.name.clone(),
        effects: profile.effects.iter().map(|(name, recipe)| (name.clone(), json(recipe))).collect(),
        bundles: profile.bundles.iter().map(|(name, bundle)| (name.clone(), json(bundle))).collect(),
        looks: profile.looks.iter().map(|(name, look)| (name.clone(), json(look))).collect(),
        tricks: profile.tricks.iter().map(|(name, tricks)| (name.clone(), json(tricks))).collect(),
        beams: std::collections::BTreeMap::new(),
        scenes: std::collections::BTreeMap::new(),
        colours: profile.colors.iter().map(json).collect(),
        palettes: palettes.map(json),
    }
}

/// A library the contract carries, as the cue engine reads it: a profile
/// holding its effects, bundles, looks, tricks and colours, and the
/// venue's palettes (its colours, the profile's added where the venue has
/// none of that name, when it carried no palettes).
///
/// # Errors
/// An entry whose JSON doesn't read, named.
pub fn library_from_contract(library: &show::Library) -> Result<(crate::profile::Profile, light_colour::Palettes), FromContractError> {
    fn read<T: serde::de::DeserializeOwned>(name: &str, json: &Json) -> Result<T, FromContractError> {
        serde_json::from_str(&json.0).map_err(|source| FromContractError {
            cue: name.to_string(),
            source,
        })
    }
    fn each<T: serde::de::DeserializeOwned>(
        map: &std::collections::BTreeMap<String, Json>,
    ) -> Result<std::collections::BTreeMap<String, T>, FromContractError> {
        map.iter().map(|(name, json)| Ok((name.clone(), read(name, json)?))).collect()
    }
    let mut profile = crate::profile::Profile {
        name: library.name.clone(),
        ..crate::profile::Profile::default()
    };
    profile.effects = each(&library.effects)?;
    profile.bundles = each(&library.bundles)?;
    profile.looks = each(&library.looks)?;
    profile.tricks = trick_presets_from_contract(library)?
        .into_iter()
        .map(|(name, preset)| (name, preset.tricks))
        .collect();
    profile.colors = library.colours.iter().map(|json| read("colour", json)).collect::<Result<_, _>>()?;
    let palettes = match &library.palettes {
        Some(json) => read("palettes", json)?,
        None => light_colour::Palettes {
            colors: profile.colors.clone(),
            ..light_colour::Palettes::default()
        },
    };
    Ok((profile, palettes))
}

/// A show's typed palettes (`show.palettes`, #868) laid over its library as
/// the cue engine reads it ([`library_from_contract`], [`beams_from_contract`]),
/// by name, a palette over a library entry of the same name:
///
/// - a colour palette is a named colour (the profile's and the venue's);
///   a split, a venue split;
/// - a position at a focus point is a venue focus point;
/// - a beam palette is a beam preset;
/// - the scheme in use puts each slot in as a colour (or a split) under
///   the slot's name, so `Primary` re-colours with the scheme.
///
/// Positions as a direction or as pan and tilt aren't laid: the venue's
/// pool names only points. The stage keeps them by name (`show_cook::Stage::
/// positions`) and a set's `position` plays them there: a direction as
/// every beam parallel to it, pan and tilt as each fixture's. Intensities
/// and FX are nothing the library names; the desk (#1149) plays them as a
/// level and an effect.
pub fn lay_palettes(
    typed: &palette::Palettes,
    profile: &mut crate::profile::Profile,
    venue: &mut light_colour::Palettes,
    beams: &mut std::collections::BTreeMap<String, crate::library::Beam>,
) {
    use palette::{Body, Distribute as By, Position};
    fn put<T>(into: &mut Vec<T>, name: &str, of: impl Fn(&T) -> &str, entry: T) {
        match into.iter_mut().find(|e| of(e) == name) {
            Some(was) => *was = entry,
            None => into.push(entry),
        }
    }
    let colour = |name: &str, c: &palette::Colour| preset_of(name, c);
    let split = |name: &str, split: &palette::Split| light_colour::ColorSplit {
        name: name.to_string(),
        colors: split.colours.iter().map(|c| light_colour::Ref::Named(c.clone())).collect(),
        distribute: match split.distribute {
            By::Cycle => light_colour::Distribute::Cycle,
            By::Spread => light_colour::Distribute::Spread,
            By::Block => light_colour::Distribute::Block,
        },
    };
    let mut lay = |name: &str, body: &Body, profile: &mut crate::profile::Profile, venue: &mut light_colour::Palettes| match body {
        Body::Colour(c) => {
            put(&mut profile.colors, name, |e| &e.name, colour(name, c));
            put(&mut venue.colors, name, |e| &e.name, colour(name, c));
        }
        Body::Split(s) => put(&mut venue.splits, name, |e| &e.name, split(name, s)),
        Body::Position(Position::FocusPoint { x, y, z }) => put(
            &mut venue.focus,
            name,
            |e| &e.name,
            light_colour::FocusPointPreset {
                name: name.to_string(),
                target: patch::Vec3 { x: *x, y: *y, z: *z },
            },
        ),
        Body::Beam(b) => drop(beams.insert(
            name.to_string(),
            crate::library::Beam {
                values: b.values.clone(),
                meta: crate::library::Meta::default(),
            },
        )),
        Body::Position(_) | Body::Intensity(_) | Body::Fx(_) => {}
    };
    for entry in &typed.palettes {
        lay(&entry.name, &entry.body, profile, venue);
    }
    let Some(scheme) = typed.scheme.as_deref().and_then(|name| typed.scheme_named(name)) else {
        return;
    };
    for (slot, named) in &scheme.slots {
        if let Some(entry) = typed.get(palette::PaletteKind::Colour, named) {
            lay(slot, &entry.body, profile, venue);
        }
    }
}

/// Colour palette `name` as the cue engine's colour preset: the same
/// fields, so exactly (its triple alone if they somehow don't read).
fn preset_of(name: &str, colour: &palette::Colour) -> light_colour::ColorPreset {
    let mut json = serde_json::to_value(colour).unwrap_or_default();
    if let Some(fields) = json.as_object_mut() {
        fields.insert("name".into(), serde_json::Value::String(name.to_string()));
    }
    serde_json::from_value(json).unwrap_or_else(|_| light_colour::ColorPreset {
        name: name.to_string(),
        red: colour.red,
        green: colour.green,
        blue: colour.blue,
        intent: None,
        quality: None,
        scope: light_colour::preset::Scope::default(),
    })
}

/// A library's colours, colour pool and beams as typed palettes, and the
/// library left (#868, #1149 step 1c): what moves is what [`lay_palettes`]
/// puts back exactly, so the show plays the same either way.
///
/// - Each named colour of the venue's pool (`palettes`) and the profile's
///   (`colours`): one colour palette, unless the two pools hold different
///   values under one name (both kept as they are: a palette puts one
///   value in both).
/// - Each split all of whose members are names (one with an inline colour
///   stays); each focus point; each beam preset.
/// - The rest stays in the library as it was (effects, looks, scenes…).
///
/// # Errors
/// An entry whose JSON doesn't read, named.
pub fn split_library(library: &show::Library) -> Result<(show::Library, palette::Palettes), FromContractError> {
    use light_colour::Ref;
    use palette::{Body, Colour, Distribute, Palette, Position, Split};
    let (profile, venue) = library_from_contract(library)?;
    let beams = beams_from_contract(library)?;
    let as_colour = |preset: &light_colour::ColorPreset| -> Option<Colour> {
        let mut json = serde_json::to_value(preset).ok()?;
        json.as_object_mut()?.remove("name");
        serde_json::from_value(json).ok()
    };
    let pooled = library.palettes.is_some();
    let clashes = |name: &str| {
        let a = profile.colors.iter().find(|c| c.name == name);
        let b = venue.colors.iter().find(|c| c.name == name);
        pooled && matches!((a, b), (Some(a), Some(b)) if a != b)
    };
    let mut typed = palette::Palettes::default();
    let mut moved: Vec<String> = Vec::new();
    let pool = if pooled { &venue.colors } else { &profile.colors };
    for preset in pool.iter().chain(
        profile
            .colors
            .iter()
            .filter(|c| pooled && !venue.colors.iter().any(|v| v.name == c.name)),
    ) {
        if clashes(&preset.name) || moved.contains(&preset.name) {
            continue;
        }
        if let Some(colour) = as_colour(preset) {
            typed.palettes.push(Palette::new(preset.name.clone(), Body::Colour(colour)));
            moved.push(preset.name.clone());
        }
    }
    let mut kept_splits = Vec::new();
    for split in &venue.splits {
        let names: Option<Vec<String>> = split
            .colors
            .iter()
            .map(|c| if let Ref::Named(name) = c { Some(name.clone()) } else { None })
            .collect();
        match names {
            Some(colours) if !colours.is_empty() && !moved.contains(&split.name) => {
                let distribute = match split.distribute {
                    light_colour::Distribute::Cycle => Distribute::Cycle,
                    light_colour::Distribute::Spread => Distribute::Spread,
                    light_colour::Distribute::Block => Distribute::Block,
                };
                typed
                    .palettes
                    .push(Palette::new(split.name.clone(), Body::Split(Split { colours, distribute })));
            }
            _ => kept_splits.push(split.clone()),
        }
    }
    for point in &venue.focus {
        typed.palettes.push(Palette::new(
            point.name.clone(),
            Body::Position(Position::FocusPoint {
                x: point.target.x,
                y: point.target.y,
                z: point.target.z,
            }),
        ));
    }
    for (name, beam) in &beams {
        let meta = palette::Meta {
            about: beam.meta.about.clone(),
            tags: beam.meta.tags.clone(),
            folder: beam.meta.folder.clone(),
        };
        typed.palettes.push(Palette {
            name: name.clone(),
            body: Body::Beam(palette::Beam {
                values: beam.values.clone(),
            }),
            meta,
        });
    }
    let mut rest = library.clone();
    rest.beams.clear();
    rest.colours = profile
        .colors
        .iter()
        .filter(|c| !moved.contains(&c.name))
        .map(|c| Json(serde_json::to_string(c).expect("a colour serializes")))
        .collect();
    let left = light_colour::Palettes {
        colors: venue.colors.iter().filter(|c| !moved.contains(&c.name)).cloned().collect(),
        splits: kept_splits,
        focus: Vec::new(),
    };
    rest.palettes = (pooled && (!left.colors.is_empty() || !left.splits.is_empty()))
        .then(|| Json(serde_json::to_string(&left).expect("a pool serializes")));
    Ok((rest, typed))
}

/// The trick presets a library carries, as the cue engine reads them: an
/// entry is a chain of tricks (`[{"Block":2}]`, what a profile's `tricks`
/// pool holds) or a whole preset (`{"tricks":[…],"phase":{…}}`, a set's
/// library `tricks`), a chain read as a preset of only its tricks.
///
/// # Errors
/// One whose JSON doesn't read as either, named.
pub fn trick_presets_from_contract(
    library: &show::Library,
) -> Result<std::collections::BTreeMap<String, crate::library::TrickPreset>, FromContractError> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Chain(Vec<crate::tricks::Trick>),
        Preset(crate::library::TrickPreset),
    }
    library
        .tricks
        .iter()
        .map(|(name, json)| {
            let preset = match serde_json::from_str(&json.0).map_err(|source| FromContractError { cue: name.clone(), source })? {
                Entry::Chain(tricks) => crate::library::TrickPreset {
                    tricks,
                    ..crate::library::TrickPreset::default()
                },
                Entry::Preset(preset) => preset,
            };
            Ok((name.clone(), preset))
        })
        .collect()
}

/// The beam presets a library carries, as the cue engine reads them.
///
/// # Errors
/// One whose JSON doesn't read, named.
pub fn beams_from_contract(library: &show::Library) -> Result<std::collections::BTreeMap<String, crate::library::Beam>, FromContractError> {
    library
        .beams
        .iter()
        .map(|(name, json)| {
            serde_json::from_str(&json.0)
                .map(|beam| (name.clone(), beam))
                .map_err(|source| FromContractError { cue: name.clone(), source })
        })
        .collect()
}

/// A venue's role bindings as the `patch` contract carries them.
#[must_use]
pub fn bindings_to_contract(venue: &crate::profile::VenueProfile) -> patch::Bindings {
    patch::Bindings {
        roles: venue.groups.clone(),
        focus: venue.focus.clone(),
        areas: venue.areas.clone(),
        canvases: venue.canvases.clone(),
    }
}

/// The patch's role bindings as the cue engine reads a venue's.
#[must_use]
pub fn bindings_from_contract(bindings: &patch::Bindings) -> crate::profile::VenueProfile {
    crate::profile::VenueProfile {
        groups: bindings.roles.clone(),
        focus: bindings.focus.clone(),
        areas: bindings.areas.clone(),
        canvases: bindings.canvases.clone(),
        ..crate::profile::VenueProfile::default()
    }
}
