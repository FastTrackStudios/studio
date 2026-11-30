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
        fan: cue.fan.as_ref().map(json),
        mib: cue.mib,
        assert: cue.assert,
        cue_only: cue.cue_only,
        release: cue.release.clone(),
        morph: cue.morph,
        trig: cue.trig.clone(),
        commands: cue.commands.clone(),
    }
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
        fan: cue.fan.as_ref().map(|fan| serde_json::from_str(&fan.0)).transpose().map_err(failed)?,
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
        cues: list.cues.iter().zip(first_cue..).map(|(cue, n)| to_contract(cue, CueId(n))).collect(),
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
