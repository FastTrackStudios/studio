//! An effect's settings set as a person reads them: by name, in the units its
//! window shows, a choice by what it's called, several as one step.
//!
//! [`EffectSettingsAction`] is what's asked, [`settle`] the rule: each setting
//! named as the plain value the effect holds for it, or [`SettingRefused`].
//! Whoever runs it makes the values one edit of the block
//! (`signal::ChainAction::EditBlock`) and answers with what each was and is
//! ([`Settled`]).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};

use parameters::{Parameter, ParameterId, Unit};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a setting is set to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Setting {
    /// On or off.
    Switch(bool),
    /// A number in the setting's own unit, as its window shows it: 35 for
    /// 35 %, a Q of 0.7. Of a choice, its place in the list from 0.
    Number(f64),
    /// As it's written: a choice's name (`low shelf`), `-6 dB`, `2.5 kHz`,
    /// `1/8D`, `on`.
    Text(String),
}

/// Everything anyone can ask of an effect's settings. As JSON `{"action":
/// "set_effect_settings", "slot": 12, "settings": {"type_1": "low shelf"}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum EffectSettingsAction {
    /// Set settings of one of our own effects, as one undo step: all of them
    /// or, when one is refused, none. Each by its id (`gain_1`, as
    /// `plugin_query.list_effect_parameters` lists it) or its name (`B1
    /// Gain`), to a number in the unit listed, a choice by name or place, or
    /// on or off. Values are as the editor shows them: a percent is 35, the
    /// EQ's `q_1` is the real Q. Answers with what each was and is. Not for a
    /// hosted plug-in or a whole Signal chain: those take
    /// `effects.set_block_parameter`.
    SetEffectSettings {
        /// The effect (its block's id, `slot` in `plugin_query.list_effects`).
        slot: u64,
        settings: BTreeMap<String, Setting>,
    },
    /// Key an effect from another track, as one undo step: what its insert's
    /// "Key from" does. A send from that track, before its fader and never
    /// heard itself, onto channels of this one nothing else uses; the key set
    /// to those; and the effect told to listen to it. For a gate, a
    /// compressor, a de-esser, an EQ, a saturator or a hosted plug-in with a
    /// sidechain, on a track. One source at a time: another track takes the
    /// first's place. Answers with the send and its channels, what listens,
    /// and `problem` where the key would still do nothing and why.
    KeyFrom {
        /// The effect (its block's id, `slot` in `plugin_query.list_effects`).
        slot: u64,
        /// The track whose sound keys it.
        from: u64,
        /// Only this band listens, from 1: of an EQ (1 to 24, a band with a
        /// `dynrange_#` so it can move) or of a compressor split in bands.
        #[serde(default)]
        band: Option<u32>,
    },
    /// Let an effect listen to itself again, as one undo step: its key off,
    /// and the send that fed it taken off when nothing else hears it. With
    /// `band` only that band, the key kept while another band listens.
    ReleaseKey {
        slot: u64,
        #[serde(default)]
        band: Option<u32>,
    },
}

/// Why a setting isn't taken. The song is as it was.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SettingRefused {
    #[error("no effect has slot {slot}: plugin_query.list_effects lists a track's")]
    NoSuchEffect { slot: u64 },
    #[error("{effect} isn't one of our own effects: set it with effects.set_block_parameter")]
    NotOurs { effect: String },
    #[error("nothing to set")]
    NothingNamed,
    #[error("{effect} has no setting {setting}{}", near(nearest))]
    NoSuchSetting {
        effect: String,
        setting: String,
        #[serde(default)]
        nearest: Vec<String>,
    },
    #[error("{setting} is named twice, by its id and its name")]
    NamedTwice { setting: String },
    #[error("{setting} goes from {lowest} to {highest}, not {asked}")]
    OutOfRange {
        setting: String,
        asked: String,
        lowest: String,
        highest: String,
    },
    #[error("{setting} isn't {asked}: it is one of {}", choices.join(", "))]
    NotAChoice {
        setting: String,
        asked: String,
        choices: Vec<String>,
    },
    #[error("{setting} can't be {asked}: it takes {takes}")]
    Unreadable { setting: String, asked: String, takes: String },
    #[error("{effect} takes no key: a gate, comp, de-esser, eq or saturation does, or a hosted plug-in with a sidechain")]
    TakesNoKey { effect: String },
    #[error("{effect} isn't on a track's chain, and only a track can be sent a key")]
    NotOnATrack { effect: String },
    #[error("no track {track} to key it from")]
    NoSuchTrack { track: u64 },
    #[error("{effect} has {}", bands_it_has(*bands, *band))]
    NoSuchBand { effect: String, band: u32, bands: u32 },
    #[error(
        "{effect} has one key for all its bands, and band {} listens to it from track {}: key the whole effect to change it for all, or release it first",
        numbers(bands),
        numbers(from)
    )]
    KeyedElsewhere { effect: String, bands: Vec<u32>, from: Vec<u64> },
    #[error("no channels are left on the track to send a key to")]
    NoChannelsLeft,
}

fn numbers<N: ToString>(all: &[N]) -> String {
    all.iter().map(N::to_string).collect::<Vec<_>>().join(", ")
}

fn bands_it_has(bands: u32, asked: u32) -> String {
    match bands {
        0 => "no bands of its own to key: leave `band` out".to_string(),
        _ => format!("bands 1 to {bands}, not {asked}"),
    }
}

fn near(nearest: &[String]) -> String {
    if nearest.is_empty() {
        return String::new();
    }
    format!(" (near it: {})", nearest.join(", "))
}

/// One setting as it will be held.
#[derive(Debug, Clone, PartialEq)]
pub struct Settled {
    /// Its place in the effect's list.
    pub at: usize,
    /// The plain value the effect holds.
    pub held: f64,
}

/// `settings` of the effect called `effect` whose list is `all`, as it holds
/// them, in the list's order.
///
/// # Errors
/// The first that isn't one of its settings, or that it doesn't take.
pub fn settle(effect: &str, all: &[Parameter], settings: &BTreeMap<String, Setting>) -> Result<Vec<Settled>, SettingRefused> {
    if settings.is_empty() {
        return Err(SettingRefused::NothingNamed);
    }
    let mut settled: Vec<Settled> = Vec::with_capacity(settings.len());
    for (named, setting) in settings {
        let at = find(all, named).ok_or_else(|| SettingRefused::NoSuchSetting {
            effect: effect.to_string(),
            setting: named.clone(),
            nearest: nearest(all, named),
        })?;
        if settled.iter().any(|other| other.at == at) {
            return Err(SettingRefused::NamedTwice { setting: named.clone() });
        }
        let held = held(named, &all[at], setting)?;
        settled.push(Settled { at, held });
    }
    settled.sort_unstable_by_key(|one| one.at);
    Ok(settled)
}

/// Where the setting called `named` is in `all`: by its id, or by its name
/// when only one is called that.
#[must_use]
pub fn find(all: &[Parameter], named: &str) -> Option<usize> {
    let by_id = all
        .iter()
        .position(|one| matches!(&one.id, ParameterId::Name(id) if id.eq_ignore_ascii_case(named)));
    by_id.or_else(|| {
        let mut called = all
            .iter()
            .enumerate()
            .filter(|(_, one)| one.name.eq_ignore_ascii_case(named))
            .map(|(at, _)| at);
        called.next().filter(|_| called.next().is_none())
    })
}

/// `setting` as `parameter` holds it, refused rather than moved when it's not
/// a value of it.
fn held(named: &str, parameter: &Parameter, setting: &Setting) -> Result<f64, SettingRefused> {
    let asked = match setting {
        Setting::Switch(on) => if *on { "on" } else { "off" }.to_string(),
        Setting::Number(number) => number.to_string(),
        Setting::Text(text) => text.clone(),
    };
    let not_this = || match &parameter.unit {
        Unit::Choice(names) => SettingRefused::NotAChoice {
            setting: named.to_string(),
            asked: asked.clone(),
            choices: names.clone(),
        },
        Unit::Toggle => SettingRefused::Unreadable {
            setting: named.to_string(),
            asked: asked.clone(),
            takes: "on or off".to_string(),
        },
        _ => SettingRefused::Unreadable {
            setting: named.to_string(),
            asked: asked.clone(),
            takes: format!("a number{}", in_unit(parameter)),
        },
    };
    let value = match (setting, &parameter.unit) {
        (Setting::Switch(on), Unit::Toggle) => f64::from(u8::from(*on)),
        (Setting::Switch(_), _) => return Err(not_this()),
        (Setting::Number(number), _) if number.is_finite() => parameter.held(*number),
        (Setting::Number(_), _) => return Err(not_this()),
        (Setting::Text(text), _) => parameter.read(text).map_err(|_| not_this())?,
    };
    let (low, high) = (parameter.min.min(parameter.max), parameter.min.max(parameter.max));
    // A shown end read back is the end, whatever the arithmetic lost.
    let slack = 1e-9 * (high - low);
    if value < low - slack || value > high + slack {
        return Err(match &parameter.unit {
            Unit::Choice(_) | Unit::Toggle => not_this(),
            _ => SettingRefused::OutOfRange {
                setting: named.to_string(),
                asked,
                lowest: parameter.text(low),
                highest: parameter.text(high),
            },
        });
    }
    let on_a_step = parameter.clamp(value);
    if parameter.step_count().is_some() && (on_a_step - value).abs() > 1e-6 * (high - low).max(1.0) {
        return Err(match &parameter.unit {
            Unit::Choice(_) | Unit::Toggle => not_this(),
            _ => SettingRefused::Unreadable {
                setting: named.to_string(),
                asked,
                takes: format!("whole steps: {} is the nearest", parameter.text(on_a_step)),
            },
        });
    }
    Ok(on_a_step)
}

fn in_unit(parameter: &Parameter) -> String {
    match parameter.unit_text() {
        "" => String::new(),
        unit => format!(" in {unit}"),
    }
}

/// How many near ids a refusal gives.
const NEAREST: usize = 5;

/// The ids in `all` that read like `named`: what holds it or is held by it in
/// the id or the name, numbered ones once (`gain_#`).
fn nearest(all: &[Parameter], named: &str) -> Vec<String> {
    let asked = plain(named);
    let stem = asked.trim_end_matches(|c: char| c.is_ascii_digit());
    let mut near: Vec<String> = Vec::new();
    if stem.is_empty() {
        return near;
    }
    for one in all {
        let ParameterId::Name(id) = &one.id else { continue };
        let (own, name) = (plain(id), plain(&one.name));
        let bare = own.trim_end_matches(|c: char| c.is_ascii_digit());
        let alike = own.contains(stem) || name.contains(stem) || (bare.len() > 2 && stem.contains(bare));
        let pattern = parameters::unnumbered(id);
        if alike && !near.contains(&pattern) {
            near.push(pattern);
        }
    }
    near.sort_by_key(String::len);
    near.truncate(NEAREST);
    near
}

/// `text`'s letters and digits, small.
fn plain(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

#[cfg(test)]
mod tests;
